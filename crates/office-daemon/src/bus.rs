//! The event bus (plan P1.3, §4.3).
//!
//! The engine emits through [`EventBus`] (it implements [`EventSink`]) without blocking. One
//! persister task drains the queue in order: durable events are appended to the `events` table
//! in one transaction per batch (which assigns their global `seq`), ephemeral ones (token
//! chunks, status ticks) get `seq = 0`. Each envelope is then remembered in its project's
//! replay ring (500), followed by the agents' stream tails ([`StreamTails`]) and broadcast to
//! connections, in exactly the order the engine emitted.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, PoisonError};

use office_db::Db;
use office_engine::EventSink;
use office_protocol::*;
use tokio::sync::{broadcast, mpsc, oneshot};

use crate::tails::StreamTails;

/// Events kept in memory per project for reconnects (TC-WIRE-01/02).
pub const RING_SIZE: usize = 500;
/// Largest batch the persister writes in one transaction.
const MAX_BATCH: usize = 512;

// Events dominate the queue and `Flush` is rare, so boxing every event to shrink the enum
// would cost an allocation per event for nothing.
#[allow(clippy::large_enum_variant)]
enum Msg {
    Event {
        project_id: Option<String>,
        actor: String,
        ts: i64,
        event: ServerEvent,
    },
    Flush(oneshot::Sender<()>),
}

#[derive(Default)]
struct Ring {
    events: VecDeque<Envelope>,
    /// Highest `seq` pushed out of the ring (0 = nothing evicted yet).
    evicted_upto: u64,
}

struct Shared {
    live: broadcast::Sender<Arc<Envelope>>,
    rings: Mutex<HashMap<Option<String>, Ring>>,
    ring_size: usize,
    /// Highest `seq` in the database when the bus started; older events live only there.
    boot_seq: u64,
    /// What the agents' live streams hold. Updated and broadcast under one lock, so whoever
    /// subscribes under it gets every token chunk exactly once: in the tails or live.
    tails: Mutex<StreamTails>,
}

impl Shared {
    fn publish(&self, envelope: Envelope) {
        let mut tails = self.tails.lock().unwrap_or_else(PoisonError::into_inner);
        tails.apply(&envelope);
        let _ = self.live.send(Arc::new(envelope));
    }

    fn remember(&self, envelope: &Envelope) {
        if let Ok(mut rings) = self.rings.lock() {
            let ring = rings.entry(envelope.project_id.clone()).or_default();
            ring.events.push_back(envelope.clone());
            while ring.events.len() > self.ring_size {
                if let Some(old) = ring.events.pop_front() {
                    ring.evicted_upto = old.seq;
                }
            }
        }
    }
}

/// The daemon's event bus. Cheap to share (`Arc`).
pub struct EventBus {
    queue: mpsc::UnboundedSender<Msg>,
    shared: Arc<Shared>,
    db: Db,
}

impl EventBus {
    /// Starts the bus and its persister task (needs a Tokio runtime).
    pub async fn start(db: Db) -> Arc<EventBus> {
        Self::with_ring(db, RING_SIZE).await
    }

    pub async fn with_ring(db: Db, ring_size: usize) -> Arc<EventBus> {
        let boot_seq = db.read(office_db::events::max_seq).await.unwrap_or(0);
        let (queue, rx) = mpsc::unbounded_channel();
        let (live, _) = broadcast::channel(16_384);
        let shared = Arc::new(Shared {
            live,
            rings: Mutex::new(HashMap::new()),
            ring_size,
            boot_seq,
            tails: Mutex::new(StreamTails::default()),
        });
        tokio::spawn(persist(shared.clone(), db.clone(), rx));
        Arc::new(EventBus { queue, shared, db })
    }

    /// A live feed of every envelope from now on, in emit order.
    pub fn subscribe(&self) -> broadcast::Receiver<Arc<Envelope>> {
        self.shared.live.subscribe()
    }

    /// A live feed from now on, plus what the agents of `project` have streamed until now: taken
    /// at the same instant, so each token chunk is in exactly one of the two.
    pub fn subscribe_with_streams(
        &self,
        project: Option<&str>,
    ) -> (broadcast::Receiver<Arc<Envelope>>, Vec<AgentStreams>) {
        let tails = self
            .shared
            .tails
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        (self.shared.live.subscribe(), tails.agents(project))
    }

    /// What the agents of `project` have streamed until now (tests, diagnostics).
    pub fn streams(&self, project: Option<&str>) -> Vec<AgentStreams> {
        self.subscribe_with_streams(project).1
    }

    /// Waits until every event emitted so far is persisted and broadcast.
    pub async fn flush(&self) {
        let (tx, rx) = oneshot::channel();
        if self.queue.send(Msg::Flush(tx)).is_ok() {
            let _ = rx.await;
        }
    }

    /// The durable events of `project` (and app-wide ones) after `after_seq`, oldest first, or
    /// `None` when there are more than the ring holds (the client needs a snapshot instead).
    pub async fn replay(&self, project: Option<&str>, after_seq: u64) -> Option<Vec<Envelope>> {
        let limit = self.shared.ring_size;
        {
            let rings = self.shared.rings.lock().ok()?;
            let own = project.and_then(|p| rings.get(&Some(p.to_owned())));
            let global = rings.get(&None);
            let complete = after_seq >= self.shared.boot_seq
                && own.is_none_or(|r| r.evicted_upto <= after_seq)
                && global.is_none_or(|r| r.evicted_upto <= after_seq);
            if complete {
                let mut out: Vec<Envelope> = own
                    .into_iter()
                    .chain(global)
                    .flat_map(|r| r.events.iter().filter(|e| e.seq > after_seq).cloned())
                    .collect();
                out.sort_by_key(|e| e.seq);
                return (out.len() <= limit).then_some(out);
            }
        }
        // Older than this daemon's memory: read the events table.
        let p = project.map(str::to_owned);
        let rows = self
            .db
            .read(move |c| office_db::events::after(c, p.as_deref(), after_seq, limit as u32 + 1))
            .await
            .ok()?;
        if rows.len() > limit {
            return None;
        }
        Some(
            rows.into_iter()
                .filter_map(|r| {
                    serde_json::from_str::<ServerEvent>(&r.payload_json)
                        .ok()
                        .map(|event| Envelope::new(r.seq, r.project_id, r.ts, event))
                })
                .collect(),
        )
    }

    /// Envelopes currently in a project's ring (tests, diagnostics).
    pub fn ring_len(&self, project: Option<&str>) -> usize {
        self.shared
            .rings
            .lock()
            .map(|r| {
                r.get(&project.map(str::to_owned))
                    .map_or(0, |r| r.events.len())
            })
            .unwrap_or(0)
    }
}

impl EventSink for EventBus {
    fn emit(&self, project_id: Option<&str>, actor: &str, event: ServerEvent) {
        let _ = self.queue.send(Msg::Event {
            project_id: project_id.map(str::to_owned),
            actor: actor.to_owned(),
            ts: now_ms(),
            event,
        });
    }
}

type Row = (Option<String>, i64, &'static str, String, String);

async fn persist(shared: Arc<Shared>, db: Db, mut rx: mpsc::UnboundedReceiver<Msg>) {
    while let Some(first) = rx.recv().await {
        let mut batch = vec![first];
        while batch.len() < MAX_BATCH {
            match rx.try_recv() {
                Ok(m) => batch.push(m),
                Err(_) => break,
            }
        }
        let rows: Vec<Row> = batch
            .iter()
            .filter_map(|m| match m {
                Msg::Event {
                    project_id,
                    actor,
                    ts,
                    event,
                } if !event.is_ephemeral() => Some((
                    project_id.clone(),
                    *ts,
                    event.kind(),
                    actor.clone(),
                    serde_json::to_string(event).unwrap_or_default(),
                )),
                _ => None,
            })
            .collect();
        let seqs = write_rows(&db, rows).await;
        let mut seqs = seqs.into_iter();
        for m in batch {
            match m {
                Msg::Event {
                    project_id,
                    event,
                    ts,
                    ..
                } => {
                    let seq = if event.is_ephemeral() {
                        0
                    } else {
                        seqs.next().unwrap_or(0)
                    };
                    let envelope = Envelope::new(seq, project_id, ts, event);
                    if seq > 0 {
                        shared.remember(&envelope);
                    }
                    shared.publish(envelope);
                }
                Msg::Flush(done) => {
                    let _ = done.send(());
                }
            }
        }
    }
}

/// Appends rows in one transaction; if that fails (say, an event of a deleted project), row
/// by row, so one bad event cannot take the others' sequence numbers with it.
async fn write_rows(db: &Db, rows: Vec<Row>) -> Vec<u64> {
    if rows.is_empty() {
        return Vec::new();
    }
    let all = rows.clone();
    let batch = db
        .write(move |tx| {
            all.iter()
                .map(|(p, ts, kind, actor, json)| {
                    office_db::events::append(tx, p.as_deref(), *ts, kind, actor, json)
                })
                .collect::<Result<Vec<u64>, _>>()
        })
        .await;
    match batch {
        Ok(seqs) => seqs,
        Err(e) => {
            tracing::warn!(
                "cannot store {} events in one go ({e}); storing them one by one",
                rows.len()
            );
            let mut seqs = Vec::with_capacity(rows.len());
            for (p, ts, kind, actor, json) in rows {
                let seq = db
                    .write(move |tx| {
                        office_db::events::append(tx, p.as_deref(), ts, kind, &actor, &json)
                    })
                    .await
                    .unwrap_or_else(|e| {
                        tracing::warn!("dropping a {kind} event from the log: {e}");
                        0
                    });
                seqs.push(seq);
            }
            seqs
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn activity(text: &str) -> ServerEvent {
        ServerEvent::ActivityLogged {
            activity: Activity {
                id: new_id("act"),
                project_id: None,
                ts: now_ms(),
                actor: "system".into(),
                text: text.into(),
                task_id: None,
                agent_id: None,
            },
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn persists_in_order_and_replays_from_the_ring_or_the_table() {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open(dir.path().join("office.db")).unwrap();
        let bus = EventBus::with_ring(db.clone(), 5).await;
        let mut live = bus.subscribe();
        for i in 0..8 {
            bus.emit(None, "system", activity(&format!("event {i}")));
            bus.emit(
                None,
                "agt_1",
                ServerEvent::TokenStreamChunk {
                    agent_id: "agt_1".into(),
                    task_id: None,
                    stream_type: StreamType::Thought,
                    delta_text: format!("token {i}"),
                    path: None,
                },
            );
        }
        bus.flush().await;
        let mut seen = Vec::new();
        while let Ok(e) = live.try_recv() {
            seen.push(e);
        }
        assert_eq!(seen.len(), 16, "everything is broadcast, in order");
        let durable: Vec<u64> = seen.iter().filter(|e| e.seq > 0).map(|e| e.seq).collect();
        assert_eq!(durable.len(), 8);
        assert!(durable.windows(2).all(|w| w[1] == w[0] + 1));
        assert!(
            seen.iter()
                .filter(|e| e.seq == 0)
                .all(|e| matches!(e.event, ServerEvent::TokenStreamChunk { .. }))
        );
        assert_eq!(bus.ring_len(None), 5);
        // Within the ring.
        let tail = bus.replay(None, durable[4]).await.unwrap();
        assert_eq!(
            tail.iter().map(|e| e.seq).collect::<Vec<_>>(),
            durable[5..].to_vec()
        );
        // Beyond the ring but within the limit: from the table. Here the limit is 5, so 7 is
        // too many and the client needs a snapshot.
        assert!(bus.replay(None, durable[0]).await.is_none());
        let from_table = bus.replay(None, durable[2]).await.unwrap();
        assert_eq!(from_table.len(), 5);
        assert!(matches!(
            from_table[0].event,
            ServerEvent::ActivityLogged { .. }
        ));
        assert!(
            bus.replay(None, *durable.last().unwrap())
                .await
                .unwrap()
                .is_empty()
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_subscriber_gets_every_token_chunk_once_in_the_tails_or_live() {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open(dir.path().join("office.db")).unwrap();
        let bus = EventBus::start(db).await;
        const LINES: usize = 3_000;
        let emitter = {
            let bus = bus.clone();
            tokio::spawn(async move {
                for n in 0..LINES {
                    bus.emit(
                        Some("prj_1"),
                        "agt_1",
                        ServerEvent::TokenStreamChunk {
                            agent_id: "agt_1".into(),
                            task_id: Some("tsk_1".into()),
                            stream_type: StreamType::Code,
                            delta_text: format!("{n}\n"),
                            path: Some("a.ts".into()),
                        },
                    );
                    if n % 100 == 0 {
                        tokio::task::yield_now().await;
                    }
                }
            })
        };
        // Somewhere in the middle of the stream.
        tokio::task::yield_now().await;
        let (mut live, streams) = bus.subscribe_with_streams(Some("prj_1"));
        emitter.await.unwrap();
        bus.flush().await;

        let held = streams.first().map(|a| a.code[0].clone());
        let first = held.as_ref().map_or(0, |t| t.first_line as usize);
        let mut text = held.map(|t| t.text).unwrap_or_default();
        while let Ok(e) = live.try_recv() {
            if let ServerEvent::TokenStreamChunk { delta_text, .. } = &e.event {
                text.push_str(delta_text);
            }
        }
        let expected: String = (first..LINES).map(|n| format!("{n}\n")).collect();
        assert_eq!(text, expected, "every line once, from the tail's first");
        assert!(bus.streams(Some("prj_1"))[0].code[0].text.len() <= crate::tails::TAIL_BYTES);
        assert!(bus.streams(Some("prj_other")).is_empty());
    }
}
