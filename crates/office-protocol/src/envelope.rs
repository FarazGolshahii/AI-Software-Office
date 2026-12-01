//! The versioned envelope and the frames the daemon sends (plan §4.2, §4.3).

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::PROTOCOL_VERSION;
use crate::entities::ProjectId;
use crate::error::ErrorInfo;
use crate::events::ServerEvent;

/// `{ v: 1, seq, project_id, ts, event }`. `seq` is the global event sequence from the
/// `events` table; ephemeral events (token chunks, acks, status ticks) carry `seq = 0`
/// and are never replayed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Envelope {
    pub v: u16,
    pub seq: u64,
    pub project_id: Option<ProjectId>,
    pub ts: i64,
    pub event: ServerEvent,
}

impl Envelope {
    pub fn new(seq: u64, project_id: Option<ProjectId>, ts: i64, event: ServerEvent) -> Self {
        Self {
            v: PROTOCOL_VERSION,
            seq,
            project_id,
            ts,
            event,
        }
    }

    /// Ephemeral envelopes are not part of the replay sequence.
    pub fn is_ephemeral(&self) -> bool {
        self.seq == 0
    }
}

/// Every frame the daemon sends. Tagged by `type`.
///
/// Frames live for one message, so the size gap between variants costs nothing; boxing the
/// envelope would add an allocation per frame.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type")]
#[ts(export)]
pub enum ServerFrame {
    /// Answer to `Hello`, before the replay or the snapshot.
    Welcome {
        daemon_version: String,
        protocol: u16,
        session_id: String,
        /// Project the connection follows.
        project_id: Option<ProjectId>,
        /// `true` when the daemon will replay events after `last_seen_seq`;
        /// `false` when an `OfficeSnapshot` follows instead.
        replay: bool,
    },
    /// One event.
    Envelope {
        envelope: Envelope,
    },
    /// Events coalesced in one 16 ms window (TC-WIRE-03).
    Batch {
        events: Vec<Envelope>,
    },
    Pong {
        nonce: u64,
    },
    /// A protocol error; the daemon closes the socket after sending it.
    Error {
        error: ErrorInfo,
    },
}

/// WebSocket close code for a bad or missing `Hello` (ADR-0011).
pub const CLOSE_UNAUTHORIZED: u16 = 4001;
/// WebSocket close code for a protocol version the daemon does not speak.
pub const CLOSE_PROTOCOL_MISMATCH: u16 = 4002;
