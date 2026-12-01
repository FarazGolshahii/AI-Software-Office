//! Projects and their settings.

use office_protocol::{
    GateSettings, Phase, Project, ProjectSettings, ProjectStatus, ProjectSummary, TaskStatus,
};
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::sql::{bool_col, enum_col};
use crate::{DbError, DbResult};

const COLUMNS: &str = "id, name, slug, workspace_path, brief, status, phase, budget_limit_usd, \
    spent_usd, created_at, updated_at, started_at, completed_at";

fn row_project(row: &Row<'_>) -> rusqlite::Result<Project> {
    Ok(Project {
        id: row.get("id")?,
        name: row.get("name")?,
        slug: row.get("slug")?,
        workspace_path: row.get("workspace_path")?,
        brief: row.get("brief")?,
        status: enum_col(row, "status")?,
        phase: enum_col(row, "phase")?,
        budget_limit_usd: row.get("budget_limit_usd")?,
        spent_usd: row.get("spent_usd")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
        started_at: row.get("started_at")?,
        completed_at: row.get("completed_at")?,
    })
}

pub fn insert(conn: &Connection, p: &Project) -> DbResult<()> {
    conn.execute(
        &format!(
            "INSERT INTO projects ({COLUMNS}) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)"
        ),
        params![
            p.id,
            p.name,
            p.slug,
            p.workspace_path,
            p.brief,
            p.status.as_str(),
            p.phase.as_str(),
            p.budget_limit_usd,
            p.spent_usd,
            p.created_at,
            p.updated_at,
            p.started_at,
            p.completed_at
        ],
    )?;
    Ok(())
}

/// Writes every mutable field.
pub fn update(conn: &Connection, p: &Project) -> DbResult<()> {
    let n = conn.execute(
        "UPDATE projects SET name=?2, slug=?3, workspace_path=?4, brief=?5, status=?6, phase=?7,
            budget_limit_usd=?8, spent_usd=?9, updated_at=?10, started_at=?11, completed_at=?12
         WHERE id=?1",
        params![
            p.id,
            p.name,
            p.slug,
            p.workspace_path,
            p.brief,
            p.status.as_str(),
            p.phase.as_str(),
            p.budget_limit_usd,
            p.spent_usd,
            p.updated_at,
            p.started_at,
            p.completed_at
        ],
    )?;
    if n == 0 {
        return Err(DbError::NotFound(format!("project {}", p.id)));
    }
    Ok(())
}

pub fn get(conn: &Connection, id: &str) -> DbResult<Project> {
    conn.query_row(
        &format!("SELECT {COLUMNS} FROM projects WHERE id = ?1"),
        [id],
        row_project,
    )
    .optional()?
    .ok_or_else(|| DbError::NotFound(format!("project {id}")))
}

pub fn find(conn: &Connection, id: &str) -> DbResult<Option<Project>> {
    Ok(conn
        .query_row(
            &format!("SELECT {COLUMNS} FROM projects WHERE id = ?1"),
            [id],
            row_project,
        )
        .optional()?)
}

pub fn list(conn: &Connection) -> DbResult<Vec<Project>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {COLUMNS} FROM projects ORDER BY updated_at DESC"
    ))?;
    let rows = stmt.query_map([], row_project)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Projects that must resume after a restart.
pub fn list_live(conn: &Connection) -> DbResult<Vec<Project>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {COLUMNS} FROM projects WHERE status IN ('ACTIVE','PAUSED') ORDER BY updated_at DESC"
    ))?;
    let rows = stmt.query_map([], row_project)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Rows for the projects list on "Your desk".
pub fn summaries(conn: &Connection) -> DbResult<Vec<ProjectSummary>> {
    let mut stmt = conn.prepare(
        "SELECT p.id, p.name, p.status, p.phase, p.spent_usd, p.budget_limit_usd, p.updated_at,
                (SELECT COUNT(*) FROM tasks t WHERE t.project_id = p.id AND t.kind = 'WORK') AS total,
                (SELECT COUNT(*) FROM tasks t WHERE t.project_id = p.id AND t.kind = 'WORK' AND t.status = ?1) AS done
         FROM projects p ORDER BY p.updated_at DESC",
    )?;
    let rows = stmt.query_map([TaskStatus::Done.as_str()], |row| {
        Ok(ProjectSummary {
            id: row.get("id")?,
            name: row.get("name")?,
            status: enum_col(row, "status")?,
            phase: enum_col(row, "phase")?,
            spent_usd: row.get("spent_usd")?,
            budget_limit_usd: row.get("budget_limit_usd")?,
            tasks_total: row.get::<_, i64>("total")? as u32,
            tasks_done: row.get::<_, i64>("done")? as u32,
            updated_at: row.get("updated_at")?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn set_status(conn: &Connection, id: &str, status: ProjectStatus, now: i64) -> DbResult<()> {
    conn.execute(
        "UPDATE projects SET status = ?2, updated_at = ?3 WHERE id = ?1",
        params![id, status.as_str(), now],
    )?;
    Ok(())
}

pub fn set_phase(conn: &Connection, id: &str, phase: Phase, now: i64) -> DbResult<()> {
    conn.execute(
        "UPDATE projects SET phase = ?2, updated_at = ?3 WHERE id = ?1",
        params![id, phase.as_str(), now],
    )?;
    Ok(())
}

/// Adds to `spent_usd` and returns the new total.
pub fn add_spent(conn: &Connection, id: &str, cost_usd: f64, now: i64) -> DbResult<f64> {
    conn.execute(
        "UPDATE projects SET spent_usd = spent_usd + ?2, updated_at = ?3 WHERE id = ?1",
        params![id, cost_usd, now],
    )?;
    Ok(
        conn.query_row("SELECT spent_usd FROM projects WHERE id = ?1", [id], |r| {
            r.get(0)
        })?,
    )
}

pub fn set_budget_limit(conn: &Connection, id: &str, limit: f64, now: i64) -> DbResult<()> {
    conn.execute(
        "UPDATE projects SET budget_limit_usd = ?2, updated_at = ?3 WHERE id = ?1",
        params![id, limit, now],
    )?;
    Ok(())
}

/// Next free `TSK-<seq>` for a project. The golden scenario starts at 101.
pub fn next_task_seq(conn: &Connection, project_id: &str) -> DbResult<u32> {
    let max: Option<i64> = conn.query_row(
        "SELECT MAX(seq) FROM tasks WHERE project_id = ?1",
        [project_id],
        |r| r.get(0),
    )?;
    Ok(max.map_or(101, |m| m as u32 + 1))
}

fn row_settings(row: &Row<'_>) -> rusqlite::Result<ProjectSettings> {
    Ok(ProjectSettings {
        project_id: row.get("project_id")?,
        gates: GateSettings {
            after_requirements: bool_col(row, "gate_after_requirements")?,
            after_blueprint: bool_col(row, "gate_after_blueprint")?,
            before_delivery: bool_col(row, "gate_before_delivery")?,
        },
        budget_daily_usd: row.get("budget_daily_usd")?,
        warn_fraction: row.get("warn_fraction")?,
        max_rework_cycles: row.get::<_, i64>("max_rework_cycles")? as u32,
        merge_after_qa: bool_col(row, "merge_after_qa")?,
        snapshot_each_turn: bool_col(row, "snapshot_each_turn")?,
    })
}

pub fn upsert_settings(conn: &Connection, s: &ProjectSettings, now: i64) -> DbResult<()> {
    conn.execute(
        "INSERT INTO project_settings (project_id, gate_after_requirements, gate_after_blueprint,
            gate_before_delivery, budget_daily_usd, warn_fraction, max_rework_cycles, merge_after_qa,
            snapshot_each_turn, updated_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)
         ON CONFLICT(project_id) DO UPDATE SET
            gate_after_requirements=excluded.gate_after_requirements,
            gate_after_blueprint=excluded.gate_after_blueprint,
            gate_before_delivery=excluded.gate_before_delivery,
            budget_daily_usd=excluded.budget_daily_usd,
            warn_fraction=excluded.warn_fraction,
            max_rework_cycles=excluded.max_rework_cycles,
            merge_after_qa=excluded.merge_after_qa,
            snapshot_each_turn=excluded.snapshot_each_turn,
            updated_at=excluded.updated_at",
        params![
            s.project_id,
            s.gates.after_requirements,
            s.gates.after_blueprint,
            s.gates.before_delivery,
            s.budget_daily_usd,
            s.warn_fraction,
            i64::from(s.max_rework_cycles),
            s.merge_after_qa,
            s.snapshot_each_turn,
            now
        ],
    )?;
    Ok(())
}

pub fn get_settings(conn: &Connection, project_id: &str) -> DbResult<ProjectSettings> {
    Ok(conn
        .query_row(
            "SELECT * FROM project_settings WHERE project_id = ?1",
            [project_id],
            row_settings,
        )
        .optional()?
        .unwrap_or(ProjectSettings {
            project_id: project_id.to_owned(),
            gates: GateSettings::default(),
            budget_daily_usd: None,
            warn_fraction: 0.8,
            max_rework_cycles: 3,
            merge_after_qa: true,
            snapshot_each_turn: true,
        }))
}
