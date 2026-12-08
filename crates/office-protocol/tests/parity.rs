//! P1.1: JSON ↔ MessagePack round trips for every frame, event and command, and the parity
//! fixtures the TypeScript side decodes and deep-compares
//! (`apps/desktop-client/src/protocol/parity.test.ts`).
//!
//! The fixtures are written on every run, so CI's `git diff --exit-code` catches stale ones.

use std::collections::BTreeSet;
use std::path::PathBuf;

use office_protocol::codec::{from_json, from_msgpack, to_json, to_msgpack};
use office_protocol::samples;
use office_protocol::*;
use serde::Serialize;
use serde::de::DeserializeOwned;

fn round_trip<T>(value: &T) -> (String, Vec<u8>)
where
    T: Serialize + DeserializeOwned + PartialEq + std::fmt::Debug,
{
    let json = to_json(value).expect("json encode");
    let back: T = from_json(&json).expect("json decode");
    assert_eq!(&back, value, "JSON round trip changed the value");

    let packed = to_msgpack(value).expect("msgpack encode");
    let back: T = from_msgpack(&packed).expect("msgpack decode");
    assert_eq!(&back, value, "MessagePack round trip changed the value");

    // Cross-format parity: the MessagePack map decodes to the same JSON tree.
    let from_pack: serde_json::Value = from_msgpack(&packed).expect("msgpack as value");
    let from_json_text: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(
        from_pack, from_json_text,
        "MessagePack and JSON trees differ"
    );
    (json, packed)
}

fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join("parity")
}

#[test]
fn every_frame_event_and_command_round_trips_and_writes_fixtures() {
    let dir = fixtures_dir();
    std::fs::create_dir_all(&dir).unwrap();
    let mut index = Vec::new();
    // One combined file for the TypeScript test: { name, json, msgpack (base64) }.
    let mut combined = Vec::new();
    let mut write = |name: String, json: String, packed: Vec<u8>| {
        let pretty: serde_json::Value = serde_json::from_str(&json).unwrap();
        std::fs::write(
            dir.join(format!("{name}.json")),
            serde_json::to_string_pretty(&pretty).unwrap() + "\n",
        )
        .unwrap();
        std::fs::write(dir.join(format!("{name}.msgpack")), &packed).unwrap();
        combined.push(serde_json::json!({
            "name": name,
            "json": pretty,
            "msgpack": base64(&packed),
        }));
        index.push(name);
    };

    let mut event_kinds = BTreeSet::new();
    for (i, event) in samples::server_events().iter().enumerate() {
        let (json, packed) = round_trip(event);
        event_kinds.insert(event.kind());
        write(format!("event-{:02}-{}", i, event.kind()), json, packed);
    }
    // Every ServerEvent variant has a sample.
    assert_eq!(
        event_kinds.len(),
        34,
        "a ServerEvent variant lacks a sample: {event_kinds:?}"
    );

    let mut command_names = BTreeSet::new();
    for (i, command) in samples::client_commands().iter().enumerate() {
        let (json, packed) = round_trip(command);
        command_names.insert(command.name());
        write(format!("command-{:02}-{}", i, command.name()), json, packed);
    }
    assert_eq!(
        command_names.len(),
        50,
        "a ClientCommand variant lacks a sample: {command_names:?}"
    );

    for (i, frame) in samples::client_frames().iter().enumerate() {
        let (json, packed) = round_trip(frame);
        write(format!("client-frame-{i:02}"), json, packed);
    }
    for (i, frame) in samples::server_frames().iter().enumerate() {
        let (json, packed) = round_trip(frame);
        write(format!("server-frame-{i:02}"), json, packed);
    }
    let blueprint = samples::blueprint();
    let (json, packed) = round_trip(&blueprint);
    write("blueprint".to_owned(), json, packed);
    let packet = samples::handoff().packet;
    let (json, packed) = round_trip(&packet);
    write("handoff-packet".to_owned(), json, packed);
    let plan = samples::plan();
    let (json, packed) = round_trip(&plan);
    write("plan".to_owned(), json, packed);

    index.sort();
    std::fs::write(
        dir.join("index.json"),
        serde_json::to_string_pretty(&index).unwrap() + "\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("parity.json"),
        serde_json::to_string(&combined).unwrap() + "\n",
    )
    .unwrap();
}

/// Standard base64 with padding (no dependency needed for a fixture writer).
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for (i, shift) in [18, 12, 6, 0].into_iter().enumerate() {
            if i <= chunk.len() {
                out.push(ALPHABET[((n >> shift) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[test]
fn tagged_shapes_match_the_plan() {
    // `{ v: 1, seq, project_id, ts, event }` with the event tagged by `type`.
    let env = Envelope::new(
        5,
        Some("prj_1".into()),
        10,
        ServerEvent::OfficeRunState { running: true },
    );
    let value = serde_json::to_value(&env).unwrap();
    assert_eq!(value["v"], 1);
    assert_eq!(value["seq"], 5);
    assert_eq!(value["event"]["type"], "OfficeRunState");

    let frame = ClientFrame::Command {
        request_id: "r1".into(),
        command: ClientCommand::InterruptAgent {
            agent_id: "agt_1".into(),
            directive: None,
        },
    };
    let value = serde_json::to_value(&frame).unwrap();
    assert_eq!(value["type"], "Command");
    assert_eq!(value["command"]["type"], "InterruptAgent");

    // Optional command fields may be omitted by clients.
    let cmd: ClientCommand =
        from_json(r#"{"type":"UpdateBudgetLimit","new_limit_usd":2.0}"#).unwrap();
    assert_eq!(
        cmd,
        ClientCommand::UpdateBudgetLimit {
            project_id: None,
            new_limit_usd: 2.0,
            resume_all: true,
            warn_again: true
        }
    );
    let err = serde_json::to_value(ErrorInfo::new(ErrorCode::ErrBudgetFrozen, "cap")).unwrap();
    assert_eq!(err["code"], "ERR_BUDGET_FROZEN");
}

#[test]
fn ephemeral_events_are_marked() {
    for event in samples::server_events() {
        let ephemeral = event.is_ephemeral();
        match event {
            ServerEvent::TokenStreamChunk { .. } | ServerEvent::CommandAck { .. } => {
                assert!(ephemeral)
            }
            ServerEvent::TaskTransitioned { .. } | ServerEvent::AgentStateChanged { .. } => {
                assert!(!ephemeral)
            }
            _ => {}
        }
    }
}
