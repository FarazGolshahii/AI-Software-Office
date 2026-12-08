//! Notifications while the window is closed (ADR-0020). Closing the window destroys the
//! webview, so this thread watches the daemon instead and turns new "needs you" alerts into
//! system notifications. It stops as soon as the window opens again; while the webview
//! exists it notifies on its own (`lib/native.ts`).

use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use office_protocol::{AlertSeverity, AlertStatus, ServerEvent};
use tauri::{AppHandle, Manager};

use crate::wire::{Wire, envelopes};
use crate::{Shell, notify, tray};

const CLIENT: &str = concat!("desktop-tray/", env!("CARGO_PKG_VERSION"));
const MAX_BACKOFF: Duration = Duration::from_secs(30);

/// One relay at a time: each start bumps the generation, and a thread whose generation is
/// stale ends at its next read tick.
#[derive(Default)]
pub struct Relay {
    generation: AtomicU64,
}

impl Relay {
    pub fn start(&self, app: &AppHandle) {
        let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        let app = app.clone();
        let spawned = std::thread::Builder::new()
            .name("office-relay".into())
            .spawn(move || run(&app, generation));
        if let Err(e) = spawned {
            eprintln!("ai-office: could not start the notification relay: {e}");
        }
    }

    pub fn stop(&self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
    }

    fn current(&self, generation: u64) -> bool {
        self.generation.load(Ordering::SeqCst) == generation
    }
}

fn run(app: &AppHandle, generation: u64) {
    let shell = app.state::<Shell>();
    let mut seen: HashSet<String> = HashSet::new();
    let mut backoff = Duration::from_secs(1);
    while shell.relay.current(generation) {
        // Never starts the daemon: after "Quit service" there is nothing to relay.
        if let Some(endpoint) = shell.service.probe()
            && let Ok(mut wire) = Wire::connect(&endpoint, CLIENT)
        {
            backoff = Duration::from_secs(1);
            loop {
                if !shell.relay.current(generation) {
                    wire.close();
                    return;
                }
                match wire.next() {
                    Ok(Some(frame)) => {
                        for envelope in envelopes(frame) {
                            handle(app, envelope.event, &mut seen);
                        }
                    }
                    Ok(None) => {}
                    Err(_) => break,
                }
            }
        }
        // Wait before trying again, still checking whether the window came back.
        let until = Instant::now() + backoff;
        while Instant::now() < until && shell.relay.current(generation) {
            std::thread::sleep(Duration::from_millis(200));
        }
        backoff = (backoff * 2).min(MAX_BACKOFF);
    }
}

fn handle(app: &AppHandle, event: ServerEvent, seen: &mut HashSet<String>) {
    match event {
        ServerEvent::OfficeSnapshot { snapshot } => {
            // Alerts open before the window closed are not news; only later ones notify.
            seen.extend(snapshot.alerts.iter().map(|a| a.id.clone()));
            tray::set_running(app, snapshot.running);
        }
        ServerEvent::ScrumAlert { alert } => {
            if should_notify(alert.status, alert.severity) && seen.insert(alert.id.clone()) {
                notify(app, &alert.title, &alert.message);
            }
        }
        ServerEvent::OfficeRunState { running } => tray::set_running(app, running),
        _ => {}
    }
}

/// Only alerts that stop work or wait for a decision interrupt someone who closed the window.
fn should_notify(status: AlertStatus, severity: AlertSeverity) -> bool {
    status == AlertStatus::Open
        && matches!(severity, AlertSeverity::Critical | AlertSeverity::NeedsYou)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_open_alerts_that_need_you_notify() {
        assert!(should_notify(AlertStatus::Open, AlertSeverity::Critical));
        assert!(should_notify(AlertStatus::Open, AlertSeverity::NeedsYou));
        assert!(!should_notify(AlertStatus::Open, AlertSeverity::Warning));
        assert!(!should_notify(AlertStatus::Open, AlertSeverity::Info));
        assert!(!should_notify(AlertStatus::Open, AlertSeverity::Security));
        assert!(!should_notify(
            AlertStatus::Resolved,
            AlertSeverity::Critical
        ));
    }

    #[test]
    fn a_new_start_retires_the_old_thread() {
        let relay = Relay::default();
        relay.generation.store(3, Ordering::SeqCst);
        assert!(relay.current(3));
        relay.stop();
        assert!(!relay.current(3));
    }
}
