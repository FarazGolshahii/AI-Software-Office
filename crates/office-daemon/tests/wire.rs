//! The daemon's transport (plan §4.3, P1.3): TC-WIRE-01 (replay after a short gap), TC-WIRE-02
//! (snapshot after a long gap), TC-WIRE-03 (16 ms coalescing), the ADR-0011 handshake
//! (Origin allowlist, `Hello{token}` first, close codes 4001 / 4002), commands and
//! `CommandAck`, the control channel, the single-instance lock and graceful shutdown.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use office_daemon::{Daemon, DaemonConfig, DaemonError, DataDir, EventBus, control};
use office_engine::EventSink;
use office_llm::MemoryStore;
use office_protocol::codec::{from_msgpack, to_msgpack};
use office_protocol::*;
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::{self, Message};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

const APP_ORIGIN: &str = "http://tauri.localhost";
const QUIET: Duration = Duration::from_millis(400);

fn config(dir: &std::path::Path) -> DaemonConfig {
    let mut c = DaemonConfig::new(DataDir::new(dir.join("home")));
    c.status_every = Duration::from_secs(3600);
    c.secrets = Some(Arc::new(MemoryStore::new()));
    c
}

async fn start(dir: &std::path::Path) -> Daemon {
    Daemon::start(config(dir)).await.expect("the daemon starts")
}

/// A draft project to hang events on.
async fn project(daemon: &Daemon, dir: &std::path::Path) -> String {
    let ws = dir.join("workspace");
    std::fs::create_dir_all(&ws).unwrap();
    match daemon
        .engine
        .handle(
            ClientCommand::CreateProject {
                name: "Wire test".into(),
                workspace_path: ws.display().to_string(),
                brief: "Events only.".into(),
                budget_limit_usd: 1.0,
                budget_daily_usd: None,
                gates: None,
                team_preset: Some("scrum-only".into()),
            },
            "user",
        )
        .await
        .unwrap()
    {
        Some(CommandResult::Created { id }) => id,
        other => panic!("{other:?}"),
    }
}

fn activity(project: &str, n: usize) -> ServerEvent {
    ServerEvent::ActivityLogged {
        activity: Activity {
            id: new_id("act"),
            project_id: Some(project.to_owned()),
            ts: now_ms(),
            actor: "system".into(),
            text: format!("event {n}"),
            task_id: None,
            agent_id: None,
        },
    }
}

async fn emit_activities(bus: &EventBus, project: &str, range: std::ops::RangeInclusive<usize>) {
    for n in range {
        bus.emit(Some(project), "system", activity(project, n));
    }
    bus.flush().await;
}

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

async fn connect(daemon: &Daemon, origin: Option<&str>) -> Result<Socket, tungstenite::Error> {
    let mut request = daemon.endpoint.url.as_str().into_client_request()?;
    if let Some(o) = origin {
        request.headers_mut().insert("Origin", o.parse().unwrap());
    }
    tokio_tungstenite::connect_async(request)
        .await
        .map(|(ws, _)| ws)
}

async fn send(ws: &mut Socket, frame: &ClientFrame) {
    ws.send(Message::Binary(to_msgpack(frame).unwrap().into()))
        .await
        .unwrap();
}

fn hello(token: &str, last_seen_seq: Option<u64>, project_id: Option<String>) -> ClientFrame {
    ClientFrame::Hello {
        token: token.into(),
        client: "wire-test/1".into(),
        protocol: PROTOCOL_VERSION,
        last_seen_seq,
        project_id,
        encoding: None,
    }
}

/// The next server frame, or `None` after `wait` of silence or when the socket closes.
async fn next(ws: &mut Socket, wait: Duration) -> Option<ServerFrame> {
    loop {
        match tokio::time::timeout(wait, ws.next()).await {
            Ok(Some(Ok(Message::Binary(b)))) => {
                return Some(from_msgpack(&b).expect("a ServerFrame"));
            }
            Ok(Some(Ok(Message::Ping(_) | Message::Pong(_)))) => continue,
            _ => return None,
        }
    }
}

/// The close code the daemon sent.
async fn close_code(ws: &mut Socket) -> Option<u16> {
    loop {
        match tokio::time::timeout(Duration::from_secs(6), ws.next()).await {
            Ok(Some(Ok(Message::Close(frame)))) => return frame.map(|f| u16::from(f.code)),
            Ok(Some(Ok(_))) => continue,
            _ => return None,
        }
    }
}

/// Every envelope in a frame.
fn envelopes(frame: ServerFrame) -> Vec<Envelope> {
    match frame {
        ServerFrame::Envelope { envelope } => vec![envelope],
        ServerFrame::Batch { events } => events,
        _ => Vec::new(),
    }
}

/// Reads frames until `wait` of silence; returns the durable envelopes.
async fn drain(ws: &mut Socket, wait: Duration) -> Vec<Envelope> {
    let mut out = Vec::new();
    while let Some(frame) = next(ws, wait).await {
        out.extend(envelopes(frame).into_iter().filter(|e| e.seq > 0));
    }
    out
}

fn activity_number(e: &Envelope) -> Option<usize> {
    match &e.event {
        ServerEvent::ActivityLogged { activity } => activity
            .text
            .strip_prefix("event ")
            .and_then(|n| n.parse().ok()),
        _ => None,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn tc_wire_01_short_gap_replays_exactly_the_missed_events() {
    let dir = tempfile::tempdir().unwrap();
    let daemon = start(dir.path()).await;
    let pid = project(&daemon, dir.path()).await;

    let mut ws = connect(&daemon, Some(APP_ORIGIN)).await.unwrap();
    send(
        &mut ws,
        &hello(&daemon.endpoint.token, None, Some(pid.clone())),
    )
    .await;
    let Some(ServerFrame::Welcome {
        replay,
        project_id,
        protocol,
        ..
    }) = next(&mut ws, Duration::from_secs(5)).await
    else {
        panic!("no welcome")
    };
    assert!(!replay, "a fresh client gets a snapshot");
    assert_eq!(project_id.as_deref(), Some(pid.as_str()));
    assert_eq!(protocol, PROTOCOL_VERSION);
    let snapshot = envelopes(
        next(&mut ws, Duration::from_secs(5))
            .await
            .expect("snapshot"),
    );
    assert!(matches!(
        snapshot[0].event,
        ServerEvent::OfficeSnapshot { .. }
    ));

    // Events 1..=120 arrive live.
    emit_activities(&daemon.bus, &pid, 1..=120).await;
    let seen = drain(&mut ws, QUIET).await;
    let numbers: Vec<usize> = seen.iter().filter_map(activity_number).collect();
    assert_eq!(numbers, (1..=120).collect::<Vec<_>>());
    let last_seen = seen.last().unwrap().seq;
    drop(ws);

    // 80 more while the client is away (the worker reconnects after ~5 s in the app).
    emit_activities(&daemon.bus, &pid, 121..=200).await;
    let mut ws = connect(&daemon, Some(APP_ORIGIN)).await.unwrap();
    send(
        &mut ws,
        &hello(&daemon.endpoint.token, Some(last_seen), Some(pid.clone())),
    )
    .await;
    let Some(ServerFrame::Welcome { replay, .. }) = next(&mut ws, Duration::from_secs(5)).await
    else {
        panic!("no welcome")
    };
    assert!(replay, "a gap of 80 is replayed");
    let replayed = drain(&mut ws, QUIET).await;
    let numbers: Vec<usize> = replayed.iter().filter_map(activity_number).collect();
    assert_eq!(
        numbers,
        (121..=200).collect::<Vec<_>>(),
        "exactly the missed events, in order"
    );
    assert!(
        replayed.windows(2).all(|w| w[1].seq > w[0].seq),
        "no duplicates, strictly ordered"
    );
    assert!(replayed.iter().all(|e| e.seq > last_seen));
    daemon.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn tc_wire_02_long_gap_gets_a_fresh_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    let daemon = start(dir.path()).await;
    let pid = project(&daemon, dir.path()).await;
    emit_activities(&daemon.bus, &pid, 1..=10).await;
    let last_seen = daemon.engine.snapshot(Some(&pid)).await.unwrap().last_seq;

    emit_activities(&daemon.bus, &pid, 11..=610).await;
    let mut ws = connect(&daemon, Some(APP_ORIGIN)).await.unwrap();
    send(
        &mut ws,
        &hello(&daemon.endpoint.token, Some(last_seen), Some(pid.clone())),
    )
    .await;
    let Some(ServerFrame::Welcome { replay, .. }) = next(&mut ws, Duration::from_secs(5)).await
    else {
        panic!("no welcome")
    };
    assert!(!replay, "600 missed events exceed the 500 ring");
    let frame = envelopes(
        next(&mut ws, Duration::from_secs(5))
            .await
            .expect("a snapshot"),
    );
    let ServerEvent::OfficeSnapshot { snapshot } = &frame[0].event else {
        panic!("{:?}", frame[0].event.kind())
    };
    assert!(snapshot.last_seq >= last_seen + 600);
    assert_eq!(snapshot.project.as_ref().unwrap().id, pid);
    // Nothing older trickles in after the snapshot.
    assert!(drain(&mut ws, QUIET).await.is_empty());
    daemon.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn tc_wire_03_token_streams_coalesce_to_at_most_60_frames_per_second() {
    let dir = tempfile::tempdir().unwrap();
    let daemon = start(dir.path()).await;
    let pid = project(&daemon, dir.path()).await;
    let mut ws = connect(&daemon, Some(APP_ORIGIN)).await.unwrap();
    send(
        &mut ws,
        &hello(&daemon.endpoint.token, None, Some(pid.clone())),
    )
    .await;
    let _welcome = next(&mut ws, Duration::from_secs(5)).await;
    let _snapshot = next(&mut ws, Duration::from_secs(5)).await;

    // 8 agents × 50 tokens a second for 2 seconds = 800 chunks (400 a second).
    let mut emitters = Vec::new();
    for agent in 0..8 {
        let (bus, pid) = (daemon.bus.clone(), pid.clone());
        emitters.push(tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_millis(20));
            for n in 0..100 {
                tick.tick().await;
                bus.emit(
                    Some(&pid),
                    "agent",
                    ServerEvent::TokenStreamChunk {
                        agent_id: format!("agt_{agent}"),
                        task_id: None,
                        stream_type: StreamType::Code,
                        delta_text: format!("{n:03} "),
                        path: None,
                    },
                );
            }
        }));
    }
    let started = Instant::now();
    let mut frames: Vec<Duration> = Vec::new();
    let mut text: HashMap<String, String> = HashMap::new();
    while let Some(frame) = next(&mut ws, QUIET).await {
        frames.push(started.elapsed());
        for e in envelopes(frame) {
            if let ServerEvent::TokenStreamChunk {
                agent_id,
                delta_text,
                ..
            } = e.event
            {
                text.entry(agent_id).or_default().push_str(&delta_text);
            }
        }
    }
    for e in emitters {
        e.await.unwrap();
    }
    // At most 60 frames in any one-second window.
    let worst = frames
        .iter()
        .map(|start| {
            frames
                .iter()
                .filter(|t| **t >= *start && **t < *start + Duration::from_secs(1))
                .count()
        })
        .max()
        .unwrap_or(0);
    assert!(worst <= 60, "{worst} frames in one second");
    assert!(frames.len() < 800, "{} frames for 800 chunks", frames.len());
    // Nothing lost, nothing reordered.
    let expected: String = (0..100).map(|n| format!("{n:03} ")).collect();
    assert_eq!(text.len(), 8);
    for (agent, t) in &text {
        assert_eq!(t, &expected, "{agent}'s stream");
    }
    daemon.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn handshake_refuses_foreign_origins_bad_tokens_and_old_protocols() {
    let dir = tempfile::tempdir().unwrap();
    let daemon = start(dir.path()).await;

    for origin in [Some("https://evil.example"), Some("null"), None] {
        match connect(&daemon, origin).await {
            Err(tungstenite::Error::Http(response)) => {
                assert_eq!(response.status(), 403, "{origin:?}")
            }
            other => panic!("{origin:?} was not refused: {:?}", other.map(|_| ())),
        }
    }

    let mut ws = connect(&daemon, Some(APP_ORIGIN)).await.unwrap();
    send(&mut ws, &hello("not-the-token", None, None)).await;
    assert_eq!(close_code(&mut ws).await, Some(CLOSE_UNAUTHORIZED));

    let mut ws = connect(&daemon, Some("tauri://localhost")).await.unwrap();
    send(&mut ws, &ClientFrame::Ping { nonce: 1 }).await;
    assert_eq!(
        close_code(&mut ws).await,
        Some(CLOSE_UNAUTHORIZED),
        "Hello must come first"
    );

    let mut ws = connect(&daemon, Some(APP_ORIGIN)).await.unwrap();
    send(
        &mut ws,
        &ClientFrame::Hello {
            token: daemon.endpoint.token.clone(),
            client: "old/0".into(),
            protocol: PROTOCOL_VERSION + 1,
            last_seen_seq: None,
            project_id: None,
            encoding: None,
        },
    )
    .await;
    let Some(ServerFrame::Error { error }) = next(&mut ws, Duration::from_secs(5)).await else {
        panic!("no error frame")
    };
    assert!(error.message.contains("protocol"), "{}", error.message);
    assert_eq!(close_code(&mut ws).await, Some(CLOSE_PROTOCOL_MISMATCH));

    // The endpoint file is private to this home and names the live port and token.
    let endpoint: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(daemon.data.endpoint_file()).unwrap())
            .unwrap();
    assert_eq!(endpoint["token"], daemon.endpoint.token.as_str());
    assert_eq!(endpoint["port"], daemon.endpoint.port);
    assert!(
        daemon.endpoint.url.starts_with("ws://127.0.0.1:"),
        "loopback only"
    );
    daemon.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn commands_are_acknowledged_to_their_sender() {
    let dir = tempfile::tempdir().unwrap();
    let daemon = start(dir.path()).await;
    let pid = project(&daemon, dir.path()).await;
    let mut ws = connect(&daemon, Some(APP_ORIGIN)).await.unwrap();
    send(
        &mut ws,
        &hello(&daemon.endpoint.token, None, Some(pid.clone())),
    )
    .await;
    let _welcome = next(&mut ws, Duration::from_secs(5)).await;
    let _snapshot = next(&mut ws, Duration::from_secs(5)).await;

    send(&mut ws, &ClientFrame::Ping { nonce: 42 }).await;
    send(
        &mut ws,
        &ClientFrame::Command {
            request_id: "r1".into(),
            command: ClientCommand::GetRevisions {
                agent_id: "agt_missing".into(),
            },
        },
    )
    .await;
    send(
        &mut ws,
        &ClientFrame::Command {
            request_id: "r2".into(),
            command: ClientCommand::SetDailyCap {
                project_id: pid.clone(),
                daily_cap_usd: Some(2.0),
            },
        },
    )
    .await;
    let (mut pong, mut acks) = (false, HashMap::new());
    while let Some(frame) = next(&mut ws, QUIET).await {
        match frame {
            ServerFrame::Pong { nonce } => pong = nonce == 42,
            other => {
                for e in envelopes(other) {
                    if let ServerEvent::CommandAck {
                        request_id,
                        ok,
                        error,
                        ..
                    } = e.event
                    {
                        assert_eq!(e.seq, 0, "acks are never replayed");
                        acks.insert(request_id, (ok, error));
                    }
                }
            }
        }
    }
    assert!(pong);
    assert!(
        acks["r1"].0,
        "an unknown agent has no revisions: an empty list"
    );
    assert!(acks["r2"].0);
    // The settings change reached the database.
    let settings = daemon
        .engine
        .snapshot(Some(&pid))
        .await
        .unwrap()
        .settings
        .unwrap();
    assert_eq!(settings.budget_daily_usd, Some(2.0));

    send(
        &mut ws,
        &ClientFrame::Command {
            request_id: "r3".into(),
            command: ClientCommand::SetDailyCap {
                project_id: pid.clone(),
                daily_cap_usd: Some(-1.0),
            },
        },
    )
    .await;
    let mut refused = None;
    while let Some(frame) = next(&mut ws, QUIET).await {
        for e in envelopes(frame) {
            if let ServerEvent::CommandAck {
                request_id,
                ok,
                error,
                ..
            } = e.event
                && request_id == "r3"
            {
                refused = Some((ok, error));
            }
        }
    }
    let (ok, error) = refused.expect("an ack for r3");
    assert!(!ok);
    assert_eq!(error.unwrap().code, ErrorCode::ErrInvalidArgument);
    daemon.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn control_channel_lock_and_graceful_shutdown() {
    let dir = tempfile::tempdir().unwrap();
    let daemon = start(dir.path()).await;
    let name = daemon.endpoint.control.clone();

    let health = control::request(&name, "health", Duration::from_secs(5))
        .await
        .unwrap();
    assert_eq!(health["ok"], true);
    assert_eq!(health["status"], "running");
    assert_eq!(health["pid"], std::process::id());
    let endpoint = control::request(&name, "endpoint", Duration::from_secs(5))
        .await
        .unwrap();
    assert_eq!(endpoint["token"], daemon.endpoint.token.as_str());
    assert_eq!(endpoint["url"], daemon.endpoint.url.as_str());
    let version = control::request(&name, "version", Duration::from_secs(5))
        .await
        .unwrap();
    assert_eq!(version["protocol"], PROTOCOL_VERSION);
    let unknown = control::request(&name, "dance", Duration::from_secs(5))
        .await
        .unwrap();
    assert_eq!(unknown["ok"], false);

    // One daemon per home.
    match Daemon::start(config(dir.path())).await {
        Err(DaemonError::Lock(_)) => {}
        Err(other) => panic!("wrong error: {other}"),
        Ok(_) => panic!("a second daemon started on the same home"),
    }

    // "Quit service" from the tray: shutdown over the control channel.
    let bye = control::request(&name, "shutdown", Duration::from_secs(5))
        .await
        .unwrap();
    assert_eq!(bye["status"], "stopping");
    tokio::time::timeout(Duration::from_secs(5), daemon.stopped())
        .await
        .expect("the daemon stops");
    let endpoint_file = daemon.data.endpoint_file();
    daemon.shutdown().await;
    assert!(!endpoint_file.exists(), "the endpoint file is removed");
    assert!(
        control::request(&name, "health", Duration::from_millis(500))
            .await
            .is_err(),
        "the channel is closed"
    );

    // The lock is free again: the next start works and recovery runs on the same database.
    let again = start(dir.path()).await;
    assert!(
        control::request(&again.endpoint.control, "health", Duration::from_secs(5))
            .await
            .is_ok()
    );
    again.shutdown().await;
}
