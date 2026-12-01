//! DAG task nodes and dependency edges.

use std::collections::HashMap;

use office_protocol::{Criterion, Dependency, Task, TaskProgress, task_key};
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::sql::{enum_col, json_col, opt_json_col, opt_to_json, to_json};
use crate::{DbError, DbResult};

const COLUMNS: &str = "id, project_id, seq, kind, phase, title, description, assigned_role, holder_role, \
    assigned_agent_id, previous_sender_id, status, priority, board_rank, rework_count, git_branch, \
    acceptance_criteria_json, progress_json, spend_cap_usd, spent_usd, created_at, updated_at, started_at, completed_at";

fn row_task(row: &Row<'_>) -> rusqlite::Result<Task> {
    let seq = row.get::<_, i64>("seq")? as u32;
    Ok(Task {
        id: row.get("id")?,
        project_id: row.get("project_id")?,
        seq,
        key: task_key(seq),
        kind: enum_col(row, "kind")?,
        phase: enum_col(row, "phase")?,
        title: row.get("title")?,
        description: row.get("description")?,
        assigned_role: row.get("assigned_role")?,
        holder_role: row.get("holder_role")?,
        assigned_agent_id: row.get("assigned_agent_id")?,
        previous_sender_id: row.get("previous_sender_id")?,
        status: enum_col(row, "status")?,
        priority: row.get::<_, i64>("priority")? as u8,
        board_rank: row.get("board_rank")?,
        rework_count: row.get::<_, i64>("rework_count")? as u32,
        git_branch: row.get("git_branch")?,
        acceptance_criteria: json_col::<Vec<Criterion>>(row, "acceptance_criteria_json")?,
        progress: opt_json_col::<TaskProgress>(row, "progress_json")?,
        spend_cap_usd: row.get("spend_cap_usd")?,
        spent_usd: row.get("spent_usd")?,
        depends_on: Vec::new(),
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
        started_at: row.get("started_at")?,
        completed_at: row.get("completed_at")?,
    })
}

/// Inserts a task and its dependency edges.
pub fn insert(conn: &Connection, t: &Task) -> DbResult<()> {
    conn.execute(
        &format!(
            "INSERT INTO tasks ({COLUMNS}) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22,?23,?24)"
        ),
        params![
            t.id,
            t.project_id,
            i64::from(t.seq),
            t.kind.as_str(),
            t.phase.as_str(),
            t.title,
            t.description,
            t.assigned_role,
            t.holder_role,
            t.assigned_agent_id,
            t.previous_sender_id,
            t.status.as_str(),
            i64::from(t.priority),
            t.board_rank,
            i64::from(t.rework_count),
            t.git_branch,
            to_json(&t.acceptance_criteria),
            opt_to_json(&t.progress),
            t.spend_cap_usd,
            t.spent_usd,
            t.created_at,
            t.updated_at,
            t.started_at,
            t.completed_at
        ],
    )?;
    for dep in &t.depends_on {
        add_dependency(conn, &t.id, dep)?;
    }
    Ok(())
}

/// Writes every mutable column (dependencies are separate).
pub fn update(conn: &Connection, t: &Task) -> DbResult<()> {
    let n = conn.execute(
        "UPDATE tasks SET kind=?2, phase=?3, title=?4, description=?5, assigned_role=?6, holder_role=?7,
            assigned_agent_id=?8, previous_sender_id=?9, status=?10, priority=?11, board_rank=?12,
            rework_count=?13, git_branch=?14, acceptance_criteria_json=?15, progress_json=?16,
            spend_cap_usd=?17, spent_usd=?18, updated_at=?19, started_at=?20, completed_at=?21
         WHERE id=?1",
        params![
            t.id,
            t.kind.as_str(),
            t.phase.as_str(),
            t.title,
            t.description,
            t.assigned_role,
            t.holder_role,
            t.assigned_agent_id,
            t.previous_sender_id,
            t.status.as_str(),
            i64::from(t.priority),
            t.board_rank,
            i64::from(t.rework_count),
            t.git_branch,
            to_json(&t.acceptance_criteria),
            opt_to_json(&t.progress),
            t.spend_cap_usd,
            t.spent_usd,
            t.updated_at,
            t.started_at,
            t.completed_at
        ],
    )?;
    if n == 0 {
        return Err(DbError::NotFound(format!("task {}", t.id)));
    }
    Ok(())
}

/// Adds a DAG edge; a repeated edge is ignored, a self-edge is refused.
pub fn add_dependency(conn: &Connection, task_id: &str, depends_on: &str) -> DbResult<()> {
    if task_id == depends_on {
        return Err(DbError::Invalid(format!(
            "task {task_id} cannot depend on itself"
        )));
    }
    conn.execute(
        "INSERT OR IGNORE INTO task_dependencies (task_id, depends_on_task_id) VALUES (?1, ?2)",
        params![task_id, depends_on],
    )?;
    Ok(())
}

pub fn remove_dependency(conn: &Connection, task_id: &str, depends_on: &str) -> DbResult<()> {
    conn.execute(
        "DELETE FROM task_dependencies WHERE task_id = ?1 AND depends_on_task_id = ?2",
        params![task_id, depends_on],
    )?;
    Ok(())
}

pub fn get(conn: &Connection, id: &str) -> DbResult<Task> {
    let mut task = conn
        .query_row(
            &format!("SELECT {COLUMNS} FROM tasks WHERE id = ?1"),
            [id],
            row_task,
        )
        .optional()?
        .ok_or_else(|| DbError::NotFound(format!("task {id}")))?;
    let mut stmt = conn.prepare(
        "SELECT depends_on_task_id FROM task_dependencies WHERE task_id = ?1 ORDER BY depends_on_task_id",
    )?;
    task.depends_on = stmt
        .query_map([id], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    Ok(task)
}

/// Every task of a project with its dependencies, ordered by `seq`.
pub fn list(conn: &Connection, project_id: &str) -> DbResult<Vec<Task>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {COLUMNS} FROM tasks WHERE project_id = ?1 ORDER BY seq"
    ))?;
    let mut tasks: Vec<Task> = stmt
        .query_map([project_id], row_task)?
        .collect::<Result<_, _>>()?;
    let mut deps: HashMap<String, Vec<String>> = HashMap::new();
    for d in dependencies(conn, project_id)? {
        deps.entry(d.task_id)
            .or_default()
            .push(d.depends_on_task_id);
    }
    for t in &mut tasks {
        if let Some(mut d) = deps.remove(&t.id) {
            d.sort();
            t.depends_on = d;
        }
    }
    Ok(tasks)
}

pub fn dependencies(conn: &Connection, project_id: &str) -> DbResult<Vec<Dependency>> {
    let mut stmt = conn.prepare(
        "SELECT d.task_id, d.depends_on_task_id FROM task_dependencies d
         JOIN tasks t ON t.id = d.task_id WHERE t.project_id = ?1
         ORDER BY d.task_id, d.depends_on_task_id",
    )?;
    let rows = stmt.query_map([project_id], |r| {
        Ok(Dependency {
            task_id: r.get(0)?,
            depends_on_task_id: r.get(1)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Adds to a task's spend and returns the new total.
pub fn add_spent(conn: &Connection, id: &str, cost_usd: f64) -> DbResult<f64> {
    conn.execute(
        "UPDATE tasks SET spent_usd = spent_usd + ?2 WHERE id = ?1",
        params![id, cost_usd],
    )?;
    Ok(
        conn.query_row("SELECT spent_usd FROM tasks WHERE id = ?1", [id], |r| {
            r.get(0)
        })?,
    )
}

/// Tasks a given agent holds right now.
pub fn held_by(conn: &Connection, agent_id: &str) -> DbResult<Vec<String>> {
    let mut stmt = conn.prepare(
        "SELECT id FROM tasks WHERE assigned_agent_id = ?1 AND status NOT IN ('DONE','BACKLOG','READY')",
    )?;
    let rows = stmt.query_map([agent_id], |r| r.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}
