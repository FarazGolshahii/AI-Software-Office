//! Floor layout model (plan §4.5): one source of truth for desks, zones and the walkable grid.
//!
//! Coordinates are Office-Iso tile units (plan §1.5): the client projects them with
//! `P(x, y, z) = [OX + (x − y)·36, OY + (x + y)·18 − z]`. The walkable mask is a grid of
//! whole tiles used by the client's A* (ADR-0009).

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::enums::{Facing, FurnitureKind, HotspotKind, ZoneKind};

/// A point on the floor in tile units.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct FloorPoint {
    pub x: f64,
    pub y: f64,
}

/// The office floor for the current head count.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct FloorLayout {
    /// Room size in tiles.
    pub tiles_w: u32,
    pub tiles_h: u32,
    /// Desks per wing after the base room (ADR-0008).
    pub wing_capacity: u32,
    /// Number of wings beyond the base room.
    pub wings: u32,
    pub zones: Vec<Zone>,
    pub furniture: Vec<Furniture>,
    /// Row-major mask, `tiles_w × tiles_h`, 1 = walkable.
    pub walkable: Vec<u8>,
    pub desk_slots: Vec<DeskSlot>,
    pub hotspots: Vec<Hotspot>,
    /// Where the Scrum Master stands, beside the sprint board.
    pub board_station: FloorPoint,
    /// The CEO desk, target of escalation walks.
    pub ceo_desk: FloorPoint,
}

impl FloorLayout {
    /// Is the whole tile at (`x`, `y`) walkable?
    pub fn is_walkable(&self, x: i64, y: i64) -> bool {
        if x < 0 || y < 0 || x >= i64::from(self.tiles_w) || y >= i64::from(self.tiles_h) {
            return false;
        }
        self.walkable[(y as usize) * (self.tiles_w as usize) + x as usize] == 1
    }

    pub fn slot(&self, id: &str) -> Option<&DeskSlot> {
        self.desk_slots.iter().find(|s| s.id == id)
    }
}

/// A named area (CEO office, board, library, base room, wings).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Zone {
    pub id: String,
    pub kind: ZoneKind,
    pub label: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// A static object with a footprint (blocks walking unless it is a wall decoration).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Furniture {
    pub id: String,
    pub kind: FurnitureKind,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    /// False for wall-mounted things (windows, the board) that do not block the floor.
    pub blocks: bool,
}

/// A workstation slot. Taken slots carry the agent id; open slots are drawn dashed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct DeskSlot {
    /// `A1` … `A4`, `B1` … `B4` in the base room, `E1` … in the wings.
    pub id: String,
    /// Desk origin in tile units (the desk is 2 × 1 tiles).
    pub x: f64,
    pub y: f64,
    /// 0 for the base room.
    pub wing: u32,
    pub facing: Facing,
    /// Where the seated person is drawn (desk x + 1, y + 1.55).
    pub seat: FloorPoint,
    /// Walkable tile in front of the desk, where walks start and end.
    pub access: FloorPoint,
    pub agent_id: Option<String>,
}

/// A clickable spot on the floor (plan §1.4).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Hotspot {
    pub id: String,
    pub kind: HotspotKind,
    pub label: String,
    pub x: f64,
    pub y: f64,
    /// Client route it opens, e.g. `/board`.
    pub route: String,
}
