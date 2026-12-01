//! Agents and their immutable prompt revisions.

use office_protocol::{
    Agent, AgentBlueprint, AgentRevision, AgentState, FrozenReason, RevisionSource,
};
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::sql::{bool_col, enum_col, json_col, opt_enum_col, to_json};
use crate::{DbError, DbResult};

const COLUMNS: &str = "id, project_id, name, title, role, category_tag, system_prompt, primary_model, \
    fallback_model, avatar_sprite, avatar_tint, desk_slot, desk_x, desk_y, state, frozen_reason, is_fixed, \
    current_task_id, current_rev, allowed_tools_json, created_at, dismissed_at";

fn row_agent(row: &Row<'_>) -> rusqlite::Result<Agent> {
    Ok(Agent {
        id: row.get("id")?,
        project_id: row.get("project_id")?,
        name: row.get("name")?,
        title: row.get("title")?,
        role: row.get("role")?,
        category_tag: row.get("category_tag")?,
        avatar_sprite: row.get("avatar_sprite")?,
        avatar_tint: row.get("avatar_tint")?,
        desk_slot: row.get("desk_slot")?,
        desk_x: row.get("desk_x")?,
        desk_y: row.get("desk_y")?,
        state: enum_col(row, "state")?,
        frozen_reason: opt_enum_col(row, "frozen_reason")?,
        is_fixed: bool_col(row, "is_fixed")?,
        current_task_id: row.get("current_task_id")?,
        current_rev: row.get::<_, i64>("current_rev")? as u32,
        primary_model: row.get("primary_model")?,
        fallback_model: row.get("fallback_model")?,
        allowed_tools: json_col(row, "allowed_tools_json")?,
        status_bubble: None,
        created_at: row.get("created_at")?,
        dismissed_at: row.get("dismissed_at")?,
    })
}

/// Inserts an agent; `system_prompt` is layer 2 of its current revision.
pub fn insert(conn: &Connection, a: &Agent, system_prompt: &str) -> DbResult<()> {
    conn.execute(
        &format!(
            "INSERT INTO agents ({COLUMNS}) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22)"
        ),
        params![
            a.id,
            a.project_id,
            a.name,
            a.title,
            a.role,
            a.category_tag,
            system_prompt,
            a.primary_model,
            a.fallback_model,
            a.avatar_sprite,
            a.avatar_tint,
            a.desk_slot,
            a.desk_x,
            a.desk_y,
            a.state.as_str(),
            a.frozen_reason.map(FrozenReason::as_str),
            a.is_fixed,
            a.current_task_id,
            i64::from(a.current_rev),
            to_json(&a.allowed_tools),
            a.created_at,
            a.dismissed_at
        ],
    )?;
    Ok(())
}

/// Writes every mutable field (identity, models, desk, state, revision pointer).
pub fn update(conn: &Connection, a: &Agent, system_prompt: Option<&str>) -> DbResult<()> {
    let n = conn.execute(
        "UPDATE agents SET name=?2, title=?3, role=?4, category_tag=?5, primary_model=?6, fallback_model=?7,
            avatar_sprite=?8, avatar_tint=?9, desk_slot=?10, desk_x=?11, desk_y=?12, state=?13,
            frozen_reason=?14, is_fixed=?15, current_task_id=?16, current_rev=?17,
            allowed_tools_json=?18, dismissed_at=?19,
            system_prompt=COALESCE(?20, system_prompt)
         WHERE id=?1",
        params![
            a.id,
            a.name,
            a.title,
            a.role,
            a.category_tag,
            a.primary_model,
            a.fallback_model,
            a.avatar_sprite,
            a.avatar_tint,
            a.desk_slot,
            a.desk_x,
            a.desk_y,
            a.state.as_str(),
            a.frozen_reason.map(FrozenReason::as_str),
            a.is_fixed,
            a.current_task_id,
            i64::from(a.current_rev),
            to_json(&a.allowed_tools),
            a.dismissed_at,
            system_prompt
        ],
    )?;
    if n == 0 {
        return Err(DbError::NotFound(format!("agent {}", a.id)));
    }
    Ok(())
}

/// Updates only the state columns (the hot path).
pub fn set_state(
    conn: &Connection,
    id: &str,
    state: AgentState,
    frozen_reason: Option<FrozenReason>,
    current_task_id: Option<&str>,
) -> DbResult<()> {
    conn.execute(
        "UPDATE agents SET state=?2, frozen_reason=?3, current_task_id=?4 WHERE id=?1",
        params![
            id,
            state.as_str(),
            frozen_reason.map(FrozenReason::as_str),
            current_task_id
        ],
    )?;
    Ok(())
}

pub fn get(conn: &Connection, id: &str) -> DbResult<Agent> {
    conn.query_row(
        &format!("SELECT {COLUMNS} FROM agents WHERE id = ?1"),
        [id],
        row_agent,
    )
    .optional()?
    .ok_or_else(|| DbError::NotFound(format!("agent {id}")))
}

/// Current (not dismissed) agents of a project, in hiring order.
pub fn list_active(conn: &Connection, project_id: &str) -> DbResult<Vec<Agent>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {COLUMNS} FROM agents WHERE project_id = ?1 AND dismissed_at IS NULL ORDER BY created_at, id"
    ))?;
    let rows = stmt.query_map([project_id], row_agent)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Every agent of a project, dismissed ones included (history, ledger names).
pub fn list_all(conn: &Connection, project_id: &str) -> DbResult<Vec<Agent>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {COLUMNS} FROM agents WHERE project_id = ?1 ORDER BY created_at, id"
    ))?;
    let rows = stmt.query_map([project_id], row_agent)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn system_prompt(conn: &Connection, id: &str) -> DbResult<String> {
    conn.query_row(
        "SELECT system_prompt FROM agents WHERE id = ?1",
        [id],
        |r| r.get(0),
    )
    .optional()?
    .ok_or_else(|| DbError::NotFound(format!("agent {id}")))
}

fn row_revision(row: &Row<'_>) -> rusqlite::Result<AgentRevision> {
    Ok(AgentRevision {
        agent_id: row.get("agent_id")?,
        rev: row.get::<_, i64>("rev")? as u32,
        blueprint: json_col::<AgentBlueprint>(row, "blueprint_json")?,
        note: row.get("note")?,
        source: enum_col::<RevisionSource>(row, "source")?,
        created_at: row.get("created_at")?,
    })
}

pub fn insert_revision(conn: &Connection, r: &AgentRevision) -> DbResult<()> {
    conn.execute(
        "INSERT INTO agent_prompt_revisions (agent_id, rev, blueprint_json, note, source, created_at)
         VALUES (?1,?2,?3,?4,?5,?6)",
        params![
            r.agent_id,
            i64::from(r.rev),
            to_json(&r.blueprint),
            r.note,
            r.source.as_str(),
            r.created_at
        ],
    )?;
    Ok(())
}

pub fn get_revision(conn: &Connection, agent_id: &str, rev: u32) -> DbResult<AgentRevision> {
    conn.query_row(
        "SELECT * FROM agent_prompt_revisions WHERE agent_id = ?1 AND rev = ?2",
        params![agent_id, i64::from(rev)],
        row_revision,
    )
    .optional()?
    .ok_or_else(|| DbError::NotFound(format!("revision v{rev} of agent {agent_id}")))
}

pub fn list_revisions(conn: &Connection, agent_id: &str) -> DbResult<Vec<AgentRevision>> {
    let mut stmt =
        conn.prepare("SELECT * FROM agent_prompt_revisions WHERE agent_id = ?1 ORDER BY rev")?;
    let rows = stmt.query_map([agent_id], row_revision)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn max_revision(conn: &Connection, agent_id: &str) -> DbResult<u32> {
    let max: Option<i64> = conn.query_row(
        "SELECT MAX(rev) FROM agent_prompt_revisions WHERE agent_id = ?1",
        [agent_id],
        |r| r.get(0),
    )?;
    Ok(max.unwrap_or(0) as u32)
}
