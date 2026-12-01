//! The floor layout model (plan §4.5, P1.9): one source of truth for desks, zones, furniture
//! and the walkable grid, in Office-Iso tile units (plan §1.5).
//!
//! The base room is 18 × 13 tiles with eight desks (rows A at y 5.0 and B at y 8.6, x 3, 6, 9
//! and 12). Past eight people the office grows east by wings of [`WING_CAPACITY`] desks
//! (ADR-0008); the next wing's first two slots (`E1`, `E2`, drawn as ghost desks at x 15.2)
//! are always visible as open desks.

use office_protocol::*;

/// Desks per wing after the base room (ADR-0008: follow the drawing).
pub const WING_CAPACITY: u32 = 8;
const BASE_W: f64 = 18.0;
const ROOM_H: u32 = 13;
const ROWS: [f64; 2] = [5.0, 8.6];
const BASE_COLUMNS: [f64; 4] = [3.0, 6.0, 9.0, 12.0];
const WING_START_X: f64 = 15.2;
const WING_WIDTH: f64 = 12.0;

/// Where the Scrum Master stands, beside the sprint board.
pub const BOARD_STATION: FloorPoint = FloorPoint { x: 1.35, y: 3.85 };
/// In front of your desk in the glass office.
pub const CEO_DESK: FloorPoint = FloorPoint { x: 15.5, y: 2.6 };
/// The Scrum Master's "desk" id.
pub const BOARD_SLOT: &str = "BOARD";

fn slot(id: String, x: f64, y: f64, wing: u32) -> DeskSlot {
    DeskSlot {
        seat: FloorPoint {
            x: x + 1.0,
            y: y + 1.55,
        },
        access: FloorPoint {
            x: x + 1.0,
            y: y + 1.55,
        },
        id,
        x,
        y,
        wing,
        facing: Facing::South,
        agent_id: None,
    }
}

/// Every desk slot for an office that must seat `staff` people (the Scrum Master excluded).
fn slots_for(staff: u32) -> (Vec<DeskSlot>, u32) {
    let mut slots = Vec::new();
    for (r, &y) in ROWS.iter().enumerate() {
        for (c, &x) in BASE_COLUMNS.iter().enumerate() {
            let row = if r == 0 { 'A' } else { 'B' };
            slots.push(slot(format!("{row}{}", c + 1), x, y, 0));
        }
    }
    let wings = staff.saturating_sub(8).div_ceil(WING_CAPACITY);
    let mut e = 1;
    for w in 1..=wings {
        for i in 0..WING_CAPACITY {
            let x = WING_START_X + f64::from(i / 2) * 3.0 + f64::from(w - 1) * WING_WIDTH;
            slots.push(slot(format!("E{e}"), x, ROWS[(i % 2) as usize], w));
            e += 1;
        }
    }
    // The next wing's first two desks are drawn as open ghost desks.
    for y in ROWS {
        let x = WING_START_X + f64::from(wings) * WING_WIDTH;
        slots.push(slot(format!("E{e}"), x, y, wings + 1));
        e += 1;
    }
    (slots, wings)
}

fn furniture(
    id: &str,
    kind: FurnitureKind,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    blocks: bool,
) -> Furniture {
    Furniture {
        id: id.to_owned(),
        kind,
        x,
        y,
        w,
        h,
        blocks,
    }
}

/// The layout for `staff` desks (the Scrum Master has the board station, not a desk).
pub fn layout(staff: u32) -> FloorLayout {
    let (desk_slots, wings) = slots_for(staff);
    // Half a tile of floor past the farthest desk; the base room's ghost desks (x 15.2 … 17.2)
    // fit inside its 18 tiles.
    let far = desk_slots.iter().map(|s| s.x + 2.0).fold(0.0, f64::max);
    let tiles_w = (far + 0.5).ceil().max(BASE_W) as u32;
    let tiles_h = ROOM_H;

    let mut zones = vec![
        Zone {
            id: "base".into(),
            kind: ZoneKind::Base,
            label: "Office".into(),
            x: 0.0,
            y: 0.0,
            w: BASE_W,
            h: f64::from(ROOM_H),
        },
        Zone {
            id: "ceo".into(),
            kind: ZoneKind::CeoOffice,
            label: "Your desk".into(),
            x: 13.0,
            y: 0.0,
            w: 5.0,
            h: 3.6,
        },
        Zone {
            id: "board".into(),
            kind: ZoneKind::Board,
            label: "Sprint board".into(),
            x: 0.0,
            y: 2.0,
            w: 1.8,
            h: 3.6,
        },
        Zone {
            id: "library".into(),
            kind: ZoneKind::Library,
            label: "Library".into(),
            x: 0.0,
            y: 8.0,
            w: 2.0,
            h: 4.4,
        },
        Zone {
            id: "sandbox".into(),
            kind: ZoneKind::Sandbox,
            label: "Sandbox".into(),
            x: 0.0,
            y: 0.0,
            w: 2.2,
            h: 1.4,
        },
    ];
    for w in 1..=wings {
        let x = WING_START_X - 0.6 + f64::from(w - 1) * WING_WIDTH;
        zones.push(Zone {
            id: format!("wing-{w}"),
            kind: ZoneKind::Wing,
            label: format!("Wing {w}"),
            x,
            y: 3.8,
            w: WING_WIDTH,
            h: 8.4,
        });
    }

    let mut items = vec![
        furniture(
            "board",
            FurnitureKind::SprintBoard,
            0.0,
            2.0,
            0.2,
            3.6,
            false,
        ),
        furniture("rack-1", FurnitureKind::Rack, 0.3, 0.3, 0.8, 0.8, true),
        furniture("rack-2", FurnitureKind::Rack, 1.2, 0.3, 0.8, 0.8, true),
        furniture(
            "ceo-desk",
            FurnitureKind::CeoDesk,
            14.8,
            1.0,
            2.0,
            1.0,
            true,
        ),
        furniture(
            "glass-front",
            FurnitureKind::GlassWall,
            14.4,
            3.5,
            3.6,
            0.1,
            true,
        ),
        furniture(
            "glass-side",
            FurnitureKind::GlassWall,
            13.0,
            0.0,
            0.1,
            3.6,
            true,
        ),
        furniture("shelf-1", FurnitureKind::Shelf, 0.05, 8.1, 0.8, 1.8, true),
        furniture("shelf-2", FurnitureKind::Shelf, 0.05, 10.25, 0.8, 1.8, true),
        furniture(
            "table",
            FurnitureKind::RoundTable,
            2.3,
            10.9,
            1.4,
            1.4,
            true,
        ),
        furniture("sofa", FurnitureKind::Sofa, 4.6, 11.6, 2.2, 0.9, true),
        furniture("lamp", FurnitureKind::Lamp, 7.2, 11.8, 0.5, 0.5, true),
        furniture("plant-1", FurnitureKind::Plant, 0.3, 6.6, 0.6, 0.6, true),
        furniture("plant-2", FurnitureKind::Plant, 17.2, 4.3, 0.6, 0.6, true),
        furniture("plant-3", FurnitureKind::Plant, 17.2, 12.2, 0.6, 0.6, true),
    ];
    for (i, (x0, x1)) in [(3.2, 5.8), (6.6, 9.2), (10.0, 12.6), (14.4, 17.0)]
        .iter()
        .enumerate()
    {
        items.push(furniture(
            &format!("window-{}", i + 1),
            FurnitureKind::Window,
            *x0,
            0.0,
            x1 - x0,
            0.1,
            false,
        ));
    }
    for s in &desk_slots {
        items.push(furniture(
            &format!("desk-{}", s.id),
            FurnitureKind::Desk,
            s.x,
            s.y,
            2.0,
            1.0,
            true,
        ));
        items.push(furniture(
            &format!("chair-{}", s.id),
            FurnitureKind::Chair,
            s.x + 0.6,
            s.y + 1.2,
            0.8,
            0.7,
            false,
        ));
    }

    let mut walkable = vec![1u8; (tiles_w * tiles_h) as usize];
    for f in items.iter().filter(|f| f.blocks) {
        let (x0, y0) = (f.x.floor().max(0.0) as u32, f.y.floor().max(0.0) as u32);
        let (x1, y1) = ((f.x + f.w).ceil() as u32, (f.y + f.h).ceil() as u32);
        for ty in y0..y1.min(tiles_h) {
            for tx in x0..x1.min(tiles_w) {
                // Block a tile only when the footprint covers a real part of it.
                let ox = (f.x + f.w).min(f64::from(tx + 1)) - f.x.max(f64::from(tx));
                let oy = (f.y + f.h).min(f64::from(ty + 1)) - f.y.max(f64::from(ty));
                if ox > 0.15 && oy > 0.15 {
                    walkable[(ty * tiles_w + tx) as usize] = 0;
                }
            }
        }
    }
    // The glass office door stays open.
    walkable[(3 * tiles_w + 13) as usize] = 1;
    walkable[(3 * tiles_w + 14) as usize] = 1;

    let mut hotspots = vec![
        Hotspot {
            id: "your-desk".into(),
            kind: HotspotKind::YourDesk,
            label: "Your desk".into(),
            x: 15.5,
            y: 1.8,
            route: "/desk".into(),
        },
        Hotspot {
            id: "sprint-board".into(),
            kind: HotspotKind::SprintBoard,
            label: "Sprint board".into(),
            x: 0.6,
            y: 3.8,
            route: "/board".into(),
        },
        Hotspot {
            id: "library".into(),
            kind: HotspotKind::Library,
            label: "Library".into(),
            x: 0.6,
            y: 9.6,
            route: "/library".into(),
        },
        Hotspot {
            id: "sandbox".into(),
            kind: HotspotKind::Sandbox,
            label: "Sandbox".into(),
            x: 0.9,
            y: 0.7,
            route: "/settings#sandbox".into(),
        },
    ];
    for s in &desk_slots {
        hotspots.push(Hotspot {
            id: format!("hire-{}", s.id),
            kind: HotspotKind::Hire,
            label: "+ Hire".into(),
            x: s.seat.x,
            y: s.seat.y,
            route: format!("/office?dialog=hire&step=1&slot={}", s.id),
        });
    }

    FloorLayout {
        tiles_w,
        tiles_h,
        wing_capacity: WING_CAPACITY,
        wings,
        zones,
        furniture: items,
        walkable,
        desk_slots,
        hotspots,
        board_station: BOARD_STATION,
        ceo_desk: CEO_DESK,
    }
}

/// The layout with each agent in its seat; open-desk hire hotspots only on free desks.
pub fn layout_for(agents: &[Agent]) -> FloorLayout {
    let seated: Vec<&Agent> = agents
        .iter()
        .filter(|a| a.dismissed_at.is_none() && a.desk_slot != BOARD_SLOT)
        .collect();
    // Room for everyone, including people seated in wing slots beyond the count.
    let highest_e = seated
        .iter()
        .filter_map(|a| {
            a.desk_slot
                .strip_prefix('E')
                .and_then(|n| n.parse::<u32>().ok())
        })
        .max()
        .unwrap_or(0);
    let staff = (seated.len() as u32).max(if highest_e > 2 { 8 + highest_e } else { 0 });
    let mut layout = layout(staff);
    for s in layout.desk_slots.iter_mut() {
        s.agent_id = seated
            .iter()
            .find(|a| a.desk_slot == s.id)
            .map(|a| a.id.clone());
    }
    let taken: Vec<String> = layout
        .desk_slots
        .iter()
        .filter(|s| s.agent_id.is_some())
        .map(|s| format!("hire-{}", s.id))
        .collect();
    layout.hotspots.retain(|h| !taken.contains(&h.id));
    layout
}

/// The first open slot in reading order, growing the office if it is full.
pub fn first_open_slot(agents: &[Agent]) -> DeskSlot {
    let current = layout_for(agents);
    if let Some(s) = current.desk_slots.iter().find(|s| s.agent_id.is_none()) {
        return s.clone();
    }
    let seated = agents
        .iter()
        .filter(|a| a.dismissed_at.is_none() && a.desk_slot != BOARD_SLOT)
        .count() as u32;
    let bigger = layout(seated + 1);
    let taken: Vec<&str> = agents.iter().map(|a| a.desk_slot.as_str()).collect();
    bigger
        .desk_slots
        .into_iter()
        .find(|s| !taken.contains(&s.id.as_str()))
        .expect("a bigger layout has a free slot")
}

/// Validates a requested slot: it must exist (possibly in the next wing) and be free.
pub fn claim_slot(agents: &[Agent], requested: &str) -> Result<DeskSlot, ErrorInfo> {
    if agents
        .iter()
        .any(|a| a.dismissed_at.is_none() && a.desk_slot == requested)
    {
        return Err(ErrorInfo::conflict(format!("desk {requested} is taken")));
    }
    let seated = agents
        .iter()
        .filter(|a| a.dismissed_at.is_none() && a.desk_slot != BOARD_SLOT)
        .count() as u32;
    let bigger = layout(seated + 1);
    bigger
        .desk_slots
        .into_iter()
        .find(|s| s.id == requested)
        .ok_or_else(|| ErrorInfo::invalid(format!("there is no desk {requested} on the floor")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use office_protocol::samples;

    fn agent(id: &str, slot: &str) -> Agent {
        Agent {
            id: id.into(),
            desk_slot: slot.into(),
            ..samples::agent()
        }
    }

    #[test]
    fn base_room_matches_office_iso() {
        let l = layout(7);
        assert_eq!((l.tiles_w, l.tiles_h), (18, 13));
        assert_eq!(l.wings, 0);
        let ids: Vec<&str> = l.desk_slots.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(
            ids,
            vec!["A1", "A2", "A3", "A4", "B1", "B2", "B3", "B4", "E1", "E2"]
        );
        let b2 = l.slot("B2").unwrap();
        assert_eq!((b2.x, b2.y), (6.0, 8.6));
        assert_eq!((b2.seat.x, b2.seat.y), (7.0, 10.15));
        let e1 = l.slot("E1").unwrap();
        assert_eq!((e1.x, e1.y), (15.2, 5.0));
        assert_eq!(l.walkable.len(), 18 * 13);
        // Desks block the floor; the aisle in front of them does not.
        assert!(!l.is_walkable(3, 5));
        assert!(l.is_walkable(3, 7));
        assert!(l.is_walkable(1, 4), "the board station is reachable");
    }

    #[test]
    fn grows_a_wing_past_eight() {
        let l = layout(9);
        assert_eq!(l.wings, 1);
        assert_eq!(l.desk_slots.len(), 8 + 8 + 2);
        assert!(l.tiles_w > 18);
        assert!(l.zones.iter().any(|z| z.kind == ZoneKind::Wing));
        let l = layout(17);
        assert_eq!(l.wings, 2);
    }

    #[test]
    fn slot_allocation_and_validation() {
        let agents: Vec<Agent> = ["A1", "A2", "A3"]
            .iter()
            .enumerate()
            .map(|(i, s)| agent(&format!("a{i}"), s))
            .collect();
        assert_eq!(first_open_slot(&agents).id, "A4");
        assert!(claim_slot(&agents, "A2").is_err());
        assert_eq!(claim_slot(&agents, "B4").unwrap().id, "B4");
        assert!(claim_slot(&agents, "Z9").is_err());
        let full: Vec<Agent> = ["A1", "A2", "A3", "A4", "B1", "B2", "B3", "B4", "E1", "E2"]
            .iter()
            .enumerate()
            .map(|(i, s)| agent(&format!("a{i}"), s))
            .collect();
        let next = first_open_slot(&full);
        assert_eq!(next.id, "E3");
        let l = layout_for(&full);
        assert!(l.desk_slots.iter().filter(|s| s.agent_id.is_some()).count() == 10);
        assert!(!l.hotspots.iter().any(|h| h.id == "hire-A1"));
    }
}
