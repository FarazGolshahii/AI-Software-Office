//! Turns, handoffs (and task inboxes), consults, directives and raw tool logs.

use office_protocol::{
    Consult, Directive, DirectiveScope, Handoff, HandoffPacket, ToolLog, Turn, TurnFile,
    TurnOutcome,
};
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::sql::{enum_col, json_col, opt_enum_col, to_json};
use crate::{DbError, DbResult};

// Turns ------------------------------------------------------------------------------------

fn row_turn(row: &Row<'_>) -> rusqlite::Result<Turn> {
    Ok(Turn {
        id: row.get("id")?,
        task_id: row.get("task_id")?,
        agent_id: row.get("agent_id")?,
        model_id: row.get("model_id")?,
        started_at: row.get("started_at")?,
        ended_at: row.get("ended_at")?,
        snapshot_tree: row.get("snapshot_tree")?,
        files: json_col::<Vec<TurnFile>>(row, "files_json")?,
        outcome: opt_enum_col::<TurnOutcome>(row, "outcome")?,
        cost_usd: row.get("cost_usd")?,
    })
}

pub fn insert_turn(conn: &Connection, t: &Turn) -> DbResult<()> {
    conn.execute(
        "INSERT INTO turns (id, task_id, agent_id, model_id, started_at, ended_at, snapshot_tree, files_json, outcome, cost_usd)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
        params![
            t.id,
            t.task_id,
            t.agent_id,
            t.model_id,
            t.started_at,
            t.ended_at,
            t.snapshot_tree,
            to_json(&t.files),
            t.outcome.map(TurnOutcome::as_str),
            t.cost_usd
        ],
    )?;
    Ok(())
}

pub fn update_turn(conn: &Connection, t: &Turn) -> DbResult<()> {
    conn.execute(
        "UPDATE turns SET model_id=?2, ended_at=?3, snapshot_tree=?4, files_json=?5, outcome=?6, cost_usd=?7 WHERE id=?1",
        params![
            t.id,
            t.model_id,
            t.ended_at,
            t.snapshot_tree,
            to_json(&t.files),
            t.outcome.map(TurnOutcome::as_str),
            t.cost_usd
        ],
    )?;
    Ok(())
}

pub fn get_turn(conn: &Connection, id: &str) -> DbResult<Turn> {
    conn.query_row("SELECT * FROM turns WHERE id = ?1", [id], row_turn)
        .optional()?
        .ok_or_else(|| DbError::NotFound(format!("turn {id}")))
}

pub fn turns_for_task(conn: &Connection, task_id: &str) -> DbResult<Vec<Turn>> {
    let mut stmt =
        conn.prepare("SELECT * FROM turns WHERE task_id = ?1 ORDER BY started_at, id")?;
    let rows = stmt.query_map([task_id], row_turn)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// The agent's most recent turn that can still be undone.
pub fn last_turn_for_agent(conn: &Connection, agent_id: &str) -> DbResult<Option<Turn>> {
    Ok(conn
        .query_row(
            "SELECT * FROM turns WHERE agent_id = ?1 AND (outcome IS NULL OR outcome <> 'UNDONE')
             ORDER BY started_at DESC, id DESC LIMIT 1",
            [agent_id],
            row_turn,
        )
        .optional()?)
}

/// The agent's most recent finished turn that changed files and was not undone yet
/// ("Undo last turn" restores exactly that turn's files).
pub fn last_turn_with_files(conn: &Connection, agent_id: &str) -> DbResult<Option<Turn>> {
    Ok(conn
        .query_row(
            "SELECT * FROM turns WHERE agent_id = ?1 AND ended_at IS NOT NULL
               AND (outcome IS NULL OR outcome <> 'UNDONE') AND files_json <> '[]'
             ORDER BY started_at DESC, id DESC LIMIT 1",
            [agent_id],
            row_turn,
        )
        .optional()?)
}

/// Turns that never finished (crash recovery).
pub fn open_turns(conn: &Connection) -> DbResult<Vec<Turn>> {
    let mut stmt =
        conn.prepare("SELECT * FROM turns WHERE ended_at IS NULL ORDER BY started_at")?;
    let rows = stmt.query_map([], row_turn)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

// Handoffs ---------------------------------------------------------------------------------

fn row_handoff(row: &Row<'_>) -> rusqlite::Result<Handoff> {
    Ok(Handoff {
        id: row.get("id")?,
        project_id: row.get("project_id")?,
        task_id: row.get("task_id")?,
        from_agent_id: row.get("from_agent_id")?,
        to_agent_id: row.get("to_agent_id")?,
        handoff_type: row.get("handoff_type")?,
        route_condition: row.get("route_condition")?,
        summary: row.get("summary")?,
        artifact_paths: json_col(row, "artifact_paths_json")?,
        packet: json_col::<HandoffPacket>(row, "packet_json")?,
        created_at: row.get("created_at")?,
    })
}

pub fn insert_handoff(conn: &Connection, h: &Handoff) -> DbResult<()> {
    conn.execute(
        "INSERT INTO handoffs (id, project_id, task_id, from_agent_id, to_agent_id, handoff_type, route_condition,
            summary, artifact_paths_json, packet_json, created_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
        params![
            h.id,
            h.project_id,
            h.task_id,
            h.from_agent_id,
            h.to_agent_id,
            h.handoff_type,
            h.route_condition,
            h.summary,
            to_json(&h.artifact_paths),
            to_json(&h.packet),
            h.created_at
        ],
    )?;
    Ok(())
}

pub fn handoffs_for_task(conn: &Connection, task_id: &str) -> DbResult<Vec<Handoff>> {
    let mut stmt =
        conn.prepare("SELECT * FROM handoffs WHERE task_id = ?1 ORDER BY created_at, id")?;
    let rows = stmt.query_map([task_id], row_handoff)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn handoffs_for_project(conn: &Connection, project_id: &str) -> DbResult<Vec<Handoff>> {
    let mut stmt =
        conn.prepare("SELECT * FROM handoffs WHERE project_id = ?1 ORDER BY created_at, id")?;
    let rows = stmt.query_map([project_id], row_handoff)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Queues a delivered packet for a downstream task.
pub fn add_to_inbox(conn: &Connection, task_id: &str, handoff_id: &str) -> DbResult<()> {
    conn.execute(
        "INSERT OR IGNORE INTO task_inbox (task_id, handoff_id) VALUES (?1, ?2)",
        params![task_id, handoff_id],
    )?;
    Ok(())
}

/// Packets delivered to a task, oldest first.
pub fn inbox(conn: &Connection, task_id: &str) -> DbResult<Vec<Handoff>> {
    let mut stmt = conn.prepare(
        "SELECT h.* FROM task_inbox i JOIN handoffs h ON h.id = i.handoff_id
         WHERE i.task_id = ?1 ORDER BY h.created_at, h.id",
    )?;
    let rows = stmt.query_map([task_id], row_handoff)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

// Consults ---------------------------------------------------------------------------------

fn row_consult(row: &Row<'_>) -> rusqlite::Result<Consult> {
    Ok(Consult {
        id: row.get("id")?,
        project_id: row.get("project_id")?,
        from_agent_id: row.get("from_agent_id")?,
        to_agent_id: row.get("to_agent_id")?,
        task_id: row.get("task_id")?,
        question: row.get("question")?,
        answer: row.get("answer")?,
        asked_at: row.get("asked_at")?,
        answered_at: row.get("answered_at")?,
        cost_usd: row.get("cost_usd")?,
    })
}

pub fn upsert_consult(conn: &Connection, c: &Consult) -> DbResult<()> {
    conn.execute(
        "INSERT INTO consults (id, project_id, from_agent_id, to_agent_id, task_id, question, answer, asked_at, answered_at, cost_usd)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)
         ON CONFLICT(id) DO UPDATE SET answer=excluded.answer, answered_at=excluded.answered_at, cost_usd=excluded.cost_usd",
        params![
            c.id,
            c.project_id,
            c.from_agent_id,
            c.to_agent_id,
            c.task_id,
            c.question,
            c.answer,
            c.asked_at,
            c.answered_at,
            c.cost_usd
        ],
    )?;
    Ok(())
}

pub fn consults_for_agent(conn: &Connection, agent_id: &str, limit: u32) -> DbResult<Vec<Consult>> {
    let mut stmt = conn.prepare(
        "SELECT * FROM consults WHERE from_agent_id = ?1 OR to_agent_id = ?1 ORDER BY asked_at DESC LIMIT ?2",
    )?;
    let rows = stmt.query_map(params![agent_id, i64::from(limit)], row_consult)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

// Directives -------------------------------------------------------------------------------

fn row_directive(row: &Row<'_>) -> rusqlite::Result<Directive> {
    Ok(Directive {
        id: row.get("id")?,
        agent_id: row.get("agent_id")?,
        task_id: row.get("task_id")?,
        text: row.get("text")?,
        scope: enum_col::<DirectiveScope>(row, "scope")?,
        created_rev: row.get::<_, Option<i64>>("created_rev")?.map(|r| r as u32),
        created_at: row.get("created_at")?,
    })
}

pub fn insert_directive(conn: &Connection, d: &Directive) -> DbResult<()> {
    conn.execute(
        "INSERT INTO directives (id, agent_id, task_id, text, scope, created_rev, created_at) VALUES (?1,?2,?3,?4,?5,?6,?7)",
        params![
            d.id,
            d.agent_id,
            d.task_id,
            d.text,
            d.scope.as_str(),
            d.created_rev.map(i64::from),
            d.created_at
        ],
    )?;
    Ok(())
}

/// Task-scoped directives for an agent on a task (prompt layer 5), oldest first.
pub fn task_directives(
    conn: &Connection,
    agent_id: &str,
    task_id: &str,
) -> DbResult<Vec<Directive>> {
    let mut stmt = conn.prepare(
        "SELECT * FROM directives WHERE agent_id = ?1 AND task_id = ?2 AND scope = 'TASK' ORDER BY created_at, id",
    )?;
    let rows = stmt.query_map(params![agent_id, task_id], row_directive)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn directives_for_agent(conn: &Connection, agent_id: &str) -> DbResult<Vec<Directive>> {
    let mut stmt =
        conn.prepare("SELECT * FROM directives WHERE agent_id = ?1 ORDER BY created_at, id")?;
    let rows = stmt.query_map([agent_id], row_directive)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

// Tool logs --------------------------------------------------------------------------------

/// Stores already-redacted tool output.
pub fn insert_tool_log(
    conn: &Connection,
    turn_id: &str,
    tool: &str,
    stdout: &str,
    stderr: &str,
    exit_code: Option<i32>,
    now: i64,
) -> DbResult<i64> {
    conn.execute(
        "INSERT INTO tool_logs (turn_id, tool, stdout, stderr, exit_code, created_at) VALUES (?1,?2,?3,?4,?5,?6)",
        params![turn_id, tool, stdout, stderr, exit_code, now],
    )?;
    Ok(conn.last_insert_rowid())
}

pub fn tool_logs_for_turn(conn: &Connection, turn_id: &str) -> DbResult<Vec<ToolLog>> {
    let mut stmt = conn.prepare("SELECT * FROM tool_logs WHERE turn_id = ?1 ORDER BY id")?;
    let rows = stmt.query_map([turn_id], |row| {
        Ok(ToolLog {
            id: row.get("id")?,
            turn_id: row.get("turn_id")?,
            tool: row.get("tool")?,
            stdout: row.get("stdout")?,
            stderr: row.get("stderr")?,
            exit_code: row.get("exit_code")?,
            created_at: row.get("created_at")?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}
