//! The event log: activity feed, history, standup input, `DECISION_LOG` source and the
//! backing store of the WebSocket replay ring (plan §4.3).

use rusqlite::{Connection, Row, params};

use crate::DbResult;

/// A stored event (payload kept as JSON text).
#[derive(Debug, Clone, PartialEq)]
pub struct StoredEvent {
    pub seq: u64,
    pub project_id: Option<String>,
    pub ts: i64,
    pub kind: String,
    pub actor: String,
    pub payload_json: String,
}

fn row_event(row: &Row<'_>) -> rusqlite::Result<StoredEvent> {
    Ok(StoredEvent {
        seq: row.get::<_, i64>("seq")? as u64,
        project_id: row.get("project_id")?,
        ts: row.get("ts")?,
        kind: row.get("kind")?,
        actor: row.get("actor")?,
        payload_json: row.get("payload_json")?,
    })
}

/// Appends an event and returns its sequence number.
pub fn append(
    conn: &Connection,
    project_id: Option<&str>,
    ts: i64,
    kind: &str,
    actor: &str,
    payload_json: &str,
) -> DbResult<u64> {
    conn.execute(
        "INSERT INTO events (project_id, ts, kind, actor, payload_json) VALUES (?1,?2,?3,?4,?5)",
        params![project_id, ts, kind, actor, payload_json],
    )?;
    Ok(conn.last_insert_rowid() as u64)
}

/// Events of a project (and app-wide ones) after `after_seq`, oldest first.
pub fn after(
    conn: &Connection,
    project_id: Option<&str>,
    after_seq: u64,
    limit: u32,
) -> DbResult<Vec<StoredEvent>> {
    let mut stmt = conn.prepare(
        "SELECT * FROM events WHERE seq > ?1 AND (project_id IS NULL OR project_id = ?2)
         ORDER BY seq LIMIT ?3",
    )?;
    let rows = stmt.query_map(
        params![after_seq as i64, project_id, i64::from(limit)],
        row_event,
    )?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// The newest events of a project, newest first.
pub fn latest(
    conn: &Connection,
    project_id: &str,
    kinds: &[&str],
    limit: u32,
) -> DbResult<Vec<StoredEvent>> {
    let mut sql = String::from("SELECT * FROM events WHERE project_id = ?1");
    if !kinds.is_empty() {
        sql.push_str(" AND kind IN (");
        for (i, k) in kinds.iter().enumerate() {
            if i > 0 {
                sql.push(',');
            }
            sql.push('\'');
            sql.push_str(&k.replace('\'', ""));
            sql.push('\'');
        }
        sql.push(')');
    }
    sql.push_str(" ORDER BY seq DESC LIMIT ?2");
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params![project_id, i64::from(limit)], row_event)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Events that mention a task in their payload, oldest first (Inspector history).
pub fn for_task(
    conn: &Connection,
    project_id: &str,
    task_id: &str,
    limit: u32,
) -> DbResult<Vec<StoredEvent>> {
    let mut stmt = conn.prepare(
        "SELECT * FROM events WHERE project_id = ?1 AND instr(payload_json, ?2) > 0 ORDER BY seq LIMIT ?3",
    )?;
    let rows = stmt.query_map(params![project_id, task_id, i64::from(limit)], row_event)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Highest sequence number written so far.
pub fn max_seq(conn: &Connection) -> DbResult<u64> {
    let max: Option<i64> = conn.query_row("SELECT MAX(seq) FROM events", [], |r| r.get(0))?;
    Ok(max.unwrap_or(0) as u64)
}
