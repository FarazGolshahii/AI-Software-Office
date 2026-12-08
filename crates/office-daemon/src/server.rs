//! The data channel (ADR-0011, plan §4.3): `ws://127.0.0.1:<port>/v1`.
//!
//! 1. The upgrade is refused (403) unless `Origin` is one of the app's origins.
//! 2. The first frame must be `Hello{token}` within 5 s; otherwise close 4001 (4002 for a
//!    protocol the daemon does not speak).
//! 3. `Welcome`, then either the missed events (a gap of at most 500) or a fresh
//!    `OfficeSnapshot` with what the agents have streamed lately (token chunks are never
//!    replayed), so a page that opens mid-turn shows the live reasoning and code at once.
//! 4. Live events go out in 1/60 s micro-batches (TC-WIRE-03): at most 60 frames a second per
//!    connection, adjacent token chunks of the same stream merged. Commands are answered with
//!    a `CommandAck` to this connection only.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use axum::Router;
use axum::extract::State;
use axum::extract::ws::{CloseFrame, Message, Utf8Bytes, WebSocket, WebSocketUpgrade};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use futures_util::{SinkExt, StreamExt};
use office_engine::Engine;
use office_protocol::codec::{WireBytes, encode, from_json, from_msgpack};
use office_protocol::*;
use tokio::sync::{broadcast, mpsc};
use tokio_util::sync::CancellationToken;

use crate::bus::EventBus;

/// One micro-batch window: 60 frames per second at most.
pub const BATCH_WINDOW: Duration = Duration::from_micros(16_667);
/// Time a client has to say `Hello`.
const HELLO_TIMEOUT: Duration = Duration::from_secs(5);
/// Envelopes per replay frame.
const REPLAY_CHUNK: usize = 200;

/// Origins of the desktop app (ADR-0011); dev builds add the Vite server.
pub fn allowed_origins(dev: bool) -> Vec<String> {
    let mut origins = vec![
        "tauri://localhost".to_owned(),
        "http://tauri.localhost".to_owned(),
        "https://tauri.localhost".to_owned(),
    ];
    if dev {
        origins.push("http://localhost:1420".to_owned());
        origins.push("http://127.0.0.1:1420".to_owned());
    }
    origins
}

/// What every connection shares.
pub struct ServerState {
    pub engine: Engine,
    pub bus: Arc<EventBus>,
    pub token: String,
    pub origins: Vec<String>,
    /// Honour `encoding: JSON` (the `--json` debug flag).
    pub json_debug: bool,
    pub shutdown: CancellationToken,
    pub clients: AtomicU32,
}

pub fn router(state: Arc<ServerState>) -> Router {
    Router::new().route("/v1", get(upgrade)).with_state(state)
}

async fn upgrade(
    State(state): State<Arc<ServerState>>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    let origin = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok());
    match origin {
        Some(o) if state.origins.iter().any(|a| a == o) => {}
        Some(o) => {
            tracing::warn!("refused a WebSocket from origin {o}");
            return (StatusCode::FORBIDDEN, "origin not allowed").into_response();
        }
        None => return (StatusCode::FORBIDDEN, "origin required").into_response(),
    }
    ws.max_message_size(8 << 20)
        .on_upgrade(move |socket| async move {
            state.clients.fetch_add(1, Ordering::Relaxed);
            connection(socket, state.clone()).await;
            state.clients.fetch_sub(1, Ordering::Relaxed);
        })
}

fn same(a: &str, b: &str) -> bool {
    // Constant time for equal lengths.
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |acc, (x, y)| acc | (x ^ y))
            == 0
}

fn close(code: u16, reason: &'static str) -> Message {
    Message::Close(Some(CloseFrame {
        code,
        reason: Utf8Bytes::from_static(reason),
    }))
}

fn wire(frame: &ServerFrame, encoding: Encoding) -> Option<Message> {
    match encode(frame, encoding) {
        Ok(WireBytes::Binary(b)) => Some(Message::Binary(b.into())),
        Ok(WireBytes::Text(t)) => Some(Message::Text(t.into())),
        Err(e) => {
            tracing::warn!("cannot encode a frame: {e}");
            None
        }
    }
}

fn decode(message: &Message, json: bool) -> Option<Result<ClientFrame, String>> {
    match message {
        Message::Binary(b) => Some(from_msgpack::<ClientFrame>(b).map_err(|e| e.to_string())),
        Message::Text(t) if json => Some(from_json::<ClientFrame>(t).map_err(|e| e.to_string())),
        Message::Text(_) => Some(Err("text frames need the daemon's --json debug mode".into())),
        _ => None,
    }
}

/// Does a connection following `follow` receive this envelope?
fn relevant(envelope: &Envelope, follow: Option<&str>) -> bool {
    envelope.project_id.is_none() || envelope.project_id.as_deref() == follow
}

/// Does a live envelope go out to a client that holds everything up to `high_water`? Events
/// that clear an agent's streams always do: the streams the client got were cut when this feed
/// began, so it needs each one that came later, even when its snapshot or replay already has
/// the event itself (the client applies that once and clears its buffers again).
fn forward(envelope: &Envelope, follow: Option<&str>, high_water: u64) -> bool {
    let clears_streams = match &envelope.event {
        ServerEvent::TurnStarted { .. } => true,
        ServerEvent::AgentUpdated { agent } => agent.dismissed_at.is_some(),
        _ => false,
    };
    relevant(envelope, follow) && (envelope.seq == 0 || envelope.seq > high_water || clears_streams)
}

/// Adds an envelope to the pending micro-batch, merging it into the previous token chunk of
/// the same stream.
fn push(pending: &mut Vec<Envelope>, envelope: Envelope) {
    if let ServerEvent::TokenStreamChunk {
        agent_id,
        task_id,
        stream_type,
        delta_text,
        path,
    } = &envelope.event
        && let Some(Envelope {
            event:
                ServerEvent::TokenStreamChunk {
                    agent_id: a,
                    task_id: t,
                    stream_type: s,
                    delta_text: text,
                    path: p,
                },
            ..
        }) = pending.last_mut()
        && a == agent_id
        && t == task_id
        && s == stream_type
        && p == path
    {
        text.push_str(delta_text);
        return;
    }
    pending.push(envelope);
}

async fn connection(socket: WebSocket, state: Arc<ServerState>) {
    let (mut tx, mut rx) = socket.split();

    // Hello first.
    let first = tokio::time::timeout(HELLO_TIMEOUT, rx.next()).await;
    let hello = match first {
        Ok(Some(Ok(message))) => decode(&message, true),
        _ => None,
    };
    let Some(Ok(ClientFrame::Hello {
        token,
        client,
        protocol,
        last_seen_seq,
        project_id,
        encoding,
    })) = hello
    else {
        let _ = tx
            .send(close(CLOSE_UNAUTHORIZED, "say Hello with the token first"))
            .await;
        return;
    };
    if !same(&token, &state.token) {
        tracing::warn!("refused {client}: wrong token");
        let _ = tx.send(close(CLOSE_UNAUTHORIZED, "unauthorized")).await;
        return;
    }
    let encoding = match encoding {
        Some(Encoding::Json) if state.json_debug => Encoding::Json,
        _ => Encoding::MsgPack,
    };
    if protocol != PROTOCOL_VERSION {
        let error = ErrorInfo::invalid(format!(
            "this daemon speaks protocol v{PROTOCOL_VERSION}, not v{protocol}"
        ));
        if let Some(m) = wire(&ServerFrame::Error { error }, encoding) {
            let _ = tx.send(m).await;
        }
        let _ = tx
            .send(close(CLOSE_PROTOCOL_MISMATCH, "protocol mismatch"))
            .await;
        return;
    }
    let session_id = new_id("ses");
    tracing::info!("{client} connected ({session_id})");
    let mut follow = project_id.or_else(|| state.engine.active_project());

    // Subscribe before looking back, so nothing falls between the two. The agents' recent tokens
    // are taken at the same instant: each chunk reaches the client once, in them or live.
    let (mut live, streams) = state.bus.subscribe_with_streams(follow.as_deref());
    let replay = match last_seen_seq {
        Some(seen) => state.bus.replay(follow.as_deref(), seen).await,
        None => None,
    };
    let welcome = ServerFrame::Welcome {
        daemon_version: DAEMON_VERSION.to_owned(),
        protocol: PROTOCOL_VERSION,
        session_id: session_id.clone(),
        project_id: follow.clone(),
        replay: replay.is_some(),
    };
    let Some(m) = wire(&welcome, encoding) else {
        return;
    };
    if tx.send(m).await.is_err() {
        return;
    }
    // Events at or below the high-water mark are already with the client.
    let mut high_water = last_seen_seq.unwrap_or(0);
    match replay {
        Some(events) => {
            for chunk in events.chunks(REPLAY_CHUNK) {
                high_water = high_water.max(chunk.last().map_or(0, |e| e.seq));
                let frame = ServerFrame::Batch {
                    events: chunk.to_vec(),
                };
                let Some(m) = wire(&frame, encoding) else {
                    return;
                };
                if tx.send(m).await.is_err() {
                    return;
                }
            }
        }
        None => match snapshot_frame(&state, follow.as_deref(), streams).await {
            Some((frame, last_seq)) => {
                high_water = last_seq;
                let Some(m) = wire(&frame, encoding) else {
                    return;
                };
                if tx.send(m).await.is_err() {
                    return;
                }
            }
            None => return,
        },
    }

    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<Outgoing>();
    let mut pending: Vec<Envelope> = Vec::new();
    let mut tick = tokio::time::interval(BATCH_WINDOW);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            biased;
            _ = state.shutdown.cancelled() => {
                flush(&mut tx, &mut pending, encoding).await;
                let _ = tx.send(close(1001, "the office daemon is stopping")).await;
                break;
            }
            incoming = rx.next() => {
                let Some(Ok(message)) = incoming else { break };
                if matches!(message, Message::Close(_)) {
                    break;
                }
                match decode(&message, state.json_debug) {
                    Some(Ok(ClientFrame::Command { request_id, command })) => {
                        let (engine, out) = (state.engine.clone(), out_tx.clone());
                        tokio::spawn(async move {
                            let switch = match &command {
                                ClientCommand::SwitchProject { project_id } => Some(project_id.clone()),
                                _ => None,
                            };
                            let result = engine.handle(command, "user").await;
                            if let (Some(p), Ok(Some(CommandResult::Snapshot { snapshot }))) = (switch, &result) {
                                let _ = out.send(Outgoing::Followed { project_id: p, last_seq: snapshot.last_seq });
                            }
                            let event = match result {
                                Ok(result) => ServerEvent::CommandAck { request_id, ok: true, error: None, result },
                                Err(error) => ServerEvent::CommandAck { request_id, ok: false, error: Some(error), result: None },
                            };
                            let _ = out.send(Outgoing::Ack(Box::new(event)));
                        });
                    }
                    Some(Ok(ClientFrame::Follow { project_id })) => {
                        pending.clear();
                        follow = Some(project_id);
                        // A fresh feed, cut at the same instant as the new project's streams.
                        let (feed, streams) = state.bus.subscribe_with_streams(follow.as_deref());
                        live = feed;
                        match snapshot_frame(&state, follow.as_deref(), streams).await {
                            Some((frame, last_seq)) => {
                                high_water = last_seq;
                                if let Some(m) = wire(&frame, encoding)
                                    && tx.send(m).await.is_err()
                                {
                                    break;
                                }
                            }
                            None => break,
                        }
                    }
                    Some(Ok(ClientFrame::Ping { nonce })) => {
                        if let Some(m) = wire(&ServerFrame::Pong { nonce }, encoding)
                            && tx.send(m).await.is_err()
                        {
                            break;
                        }
                    }
                    Some(Ok(ClientFrame::Hello { .. })) => {}
                    Some(Err(e)) => {
                        let error = ErrorInfo::invalid(format!("unreadable frame: {e}"));
                        if let Some(m) = wire(&ServerFrame::Error { error }, encoding) {
                            let _ = tx.send(m).await;
                        }
                    }
                    None => {}
                }
            }
            event = live.recv() => match event {
                Ok(envelope) => {
                    if forward(&envelope, follow.as_deref(), high_water) {
                        high_water = high_water.max(envelope.seq);
                        push(&mut pending, (*envelope).clone());
                    }
                }
                Err(broadcast::error::RecvError::Lagged(missed)) => {
                    // Too slow to keep up: start over from a snapshot.
                    tracing::warn!("{session_id} fell {missed} events behind; sending a snapshot");
                    pending.clear();
                    let (feed, streams) = state.bus.subscribe_with_streams(follow.as_deref());
                    live = feed;
                    match snapshot_frame(&state, follow.as_deref(), streams).await {
                        Some((frame, last_seq)) => {
                            high_water = last_seq;
                            if let Some(m) = wire(&frame, encoding)
                                && tx.send(m).await.is_err()
                            {
                                break;
                            }
                        }
                        None => break,
                    }
                }
                Err(broadcast::error::RecvError::Closed) => break,
            },
            Some(out) = out_rx.recv() => match out {
                Outgoing::Ack(event) => push(&mut pending, Envelope::new(0, follow.clone(), now_ms(), *event)),
                Outgoing::Followed { project_id, last_seq } => {
                    pending.retain(|e| e.project_id.is_none() || e.project_id.as_deref() == Some(project_id.as_str()));
                    follow = Some(project_id);
                    high_water = high_water.max(last_seq);
                }
            },
            _ = tick.tick() => {
                if !pending.is_empty() && !flush(&mut tx, &mut pending, encoding).await {
                    break;
                }
            }
        }
    }
    tracing::info!("{session_id} disconnected");
}

enum Outgoing {
    Ack(Box<ServerEvent>),
    Followed { project_id: String, last_seq: u64 },
}

/// Sends the pending micro-batch as one frame. `false` when the socket is gone.
async fn flush(
    tx: &mut futures_util::stream::SplitSink<WebSocket, Message>,
    pending: &mut Vec<Envelope>,
    encoding: Encoding,
) -> bool {
    if pending.is_empty() {
        return true;
    }
    let frame = if pending.len() == 1 {
        ServerFrame::Envelope {
            envelope: pending.pop().expect("one envelope"),
        }
    } else {
        ServerFrame::Batch {
            events: std::mem::take(pending),
        }
    };
    pending.clear();
    match wire(&frame, encoding) {
        Some(m) => tx.send(m).await.is_ok(),
        None => true,
    }
}

/// A fresh `OfficeSnapshot` envelope, carrying `streams`, and the sequence it reflects.
async fn snapshot_frame(
    state: &ServerState,
    project: Option<&str>,
    streams: Vec<AgentStreams>,
) -> Option<(ServerFrame, u64)> {
    match state.engine.snapshot(project).await {
        Ok(mut snapshot) => {
            snapshot.streams = Some(streams);
            let last_seq = snapshot.last_seq;
            let envelope = Envelope::new(
                0,
                project.map(str::to_owned),
                now_ms(),
                ServerEvent::OfficeSnapshot {
                    snapshot: Box::new(snapshot),
                },
            );
            Some((ServerFrame::Envelope { envelope }, last_seq))
        }
        Err(e) => {
            tracing::warn!("cannot build a snapshot: {e}");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chunk(agent: &str, text: &str) -> Envelope {
        Envelope::new(
            0,
            None,
            0,
            ServerEvent::TokenStreamChunk {
                agent_id: agent.into(),
                task_id: None,
                stream_type: StreamType::Code,
                delta_text: text.into(),
                path: None,
            },
        )
    }

    #[test]
    fn adjacent_chunks_of_one_stream_merge() {
        let mut pending = Vec::new();
        push(&mut pending, chunk("kai", "fn "));
        push(&mut pending, chunk("kai", "main"));
        push(&mut pending, chunk("mia", "it("));
        push(&mut pending, chunk("kai", "()"));
        assert_eq!(pending.len(), 3);
        let ServerEvent::TokenStreamChunk { delta_text, .. } = &pending[0].event else {
            panic!()
        };
        assert_eq!(delta_text, "fn main");
    }

    #[test]
    fn events_that_clear_streams_go_out_even_when_the_client_has_them() {
        let project = Some("prj_a");
        let at =
            |seq: u64, event: ServerEvent| Envelope::new(seq, project.map(str::to_owned), 0, event);
        let turn = || ServerEvent::TurnStarted {
            turn: samples::turn(),
        };
        let mut agent = samples::agent();
        let renamed = ServerEvent::AgentUpdated {
            agent: agent.clone(),
        };
        agent.dismissed_at = Some(1);
        let dismissed = ServerEvent::AgentUpdated { agent };

        // Up to seq 40 the client has it all, from its snapshot or replay.
        assert!(!forward(&at(40, renamed.clone()), project, 40));
        assert!(forward(&at(41, renamed), project, 40));
        assert!(forward(&at(39, turn()), project, 40));
        assert!(forward(&at(40, dismissed), project, 40));
        assert!(forward(&chunk("kai", "x"), project, 40));
        // Never another project's.
        assert!(!forward(&at(39, turn()), Some("prj_b"), 40));
    }

    #[test]
    fn tokens_compare_in_full() {
        assert!(same("abc", "abc"));
        assert!(!same("abc", "abd"));
        assert!(!same("abc", "abcd"));
        assert!(allowed_origins(false).contains(&"http://tauri.localhost".to_owned()));
        assert!(!allowed_origins(false).iter().any(|o| o.contains("1420")));
    }
}
