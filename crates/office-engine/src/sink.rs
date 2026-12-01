//! Where the engine publishes events. The daemon's sink persists non-ephemeral events to the
//! `events` table (assigning `seq`), keeps the replay ring and broadcasts to clients; tests use
//! [`RecordingSink`].

use std::sync::Mutex;
use std::time::Duration;

use office_protocol::ServerEvent;

/// Receives every event the engine emits, in order. Must not block.
pub trait EventSink: Send + Sync {
    fn emit(&self, project_id: Option<&str>, actor: &str, event: ServerEvent);
}

/// One recorded event.
#[derive(Debug, Clone)]
pub struct Recorded {
    pub project_id: Option<String>,
    pub actor: String,
    pub event: ServerEvent,
}

/// Keeps every event in memory (tests and the CLI harness).
#[derive(Default)]
pub struct RecordingSink {
    events: Mutex<Vec<Recorded>>,
    notify: tokio::sync::Notify,
}

impl RecordingSink {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn events(&self) -> Vec<Recorded> {
        self.events.lock().map(|e| e.clone()).unwrap_or_default()
    }

    /// Event kinds in order (`TaskTransitioned`, …).
    pub fn kinds(&self) -> Vec<&'static str> {
        self.events
            .lock()
            .map(|e| e.iter().map(|r| r.event.kind()).collect())
            .unwrap_or_default()
    }

    pub fn count(&self, pred: impl Fn(&ServerEvent) -> bool) -> usize {
        self.events
            .lock()
            .map(|e| e.iter().filter(|r| pred(&r.event)).count())
            .unwrap_or(0)
    }

    /// Waits until `pred` holds for some event, or the timeout passes.
    pub async fn wait_for(&self, timeout: Duration, pred: impl Fn(&ServerEvent) -> bool) -> bool {
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            let notified = self.notify.notified();
            if self.count(&pred) > 0 {
                return true;
            }
            if tokio::time::timeout_at(deadline, notified).await.is_err() {
                return self.count(&pred) > 0;
            }
        }
    }

    pub fn clear(&self) {
        if let Ok(mut e) = self.events.lock() {
            e.clear();
        }
    }
}

impl EventSink for RecordingSink {
    fn emit(&self, project_id: Option<&str>, actor: &str, event: ServerEvent) {
        if let Ok(mut e) = self.events.lock() {
            e.push(Recorded {
                project_id: project_id.map(str::to_owned),
                actor: actor.to_owned(),
                event,
            });
        }
        self.notify.notify_waiters();
    }
}
