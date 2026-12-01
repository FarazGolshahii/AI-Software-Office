//! Approvals, standing permissions and Scrum Master alerts.

use office_protocol::{
    Alert, AlertAction, AlertStatus, Approval, ApprovalKind, ApprovalStatus, StandingPermission,
};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::Value;

use crate::sql::{enum_col, json_col, opt_json_col, opt_to_json, to_json};
use crate::{DbError, DbResult};

// Approvals --------------------------------------------------------------------------------

fn row_approval(row: &Row<'_>) -> rusqlite::Result<Approval> {
    Ok(Approval {
        id: row.get("id")?,
        project_id: row.get("project_id")?,
        task_id: row.get("task_id")?,
        agent_id: row.get("agent_id")?,
        kind: enum_col::<ApprovalKind>(row, "kind")?,
        payload: json_col::<Value>(row, "payload_json")?,
        status: enum_col::<ApprovalStatus>(row, "status")?,
        resolution: opt_json_col::<Value>(row, "resolution_json")?,
        created_at: row.get("created_at")?,
        resolved_at: row.get("resolved_at")?,
    })
}

pub fn insert_approval(conn: &Connection, a: &Approval) -> DbResult<()> {
    conn.execute(
        "INSERT INTO approvals (id, project_id, task_id, agent_id, kind, payload_json, status, resolution_json, created_at, resolved_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
        params![
            a.id,
            a.project_id,
            a.task_id,
            a.agent_id,
            a.kind.as_str(),
            to_json(&a.payload),
            a.status.as_str(),
            opt_to_json(&a.resolution),
            a.created_at,
            a.resolved_at
        ],
    )?;
    Ok(())
}

pub fn resolve_approval(
    conn: &Connection,
    id: &str,
    status: ApprovalStatus,
    resolution: &Value,
    now: i64,
) -> DbResult<Approval> {
    let n = conn.execute(
        "UPDATE approvals SET status=?2, resolution_json=?3, resolved_at=?4 WHERE id=?1 AND status='PENDING'",
        params![id, status.as_str(), to_json(resolution), now],
    )?;
    if n == 0 {
        return match get_approval(conn, id) {
            Ok(_) => Err(DbError::Conflict(format!(
                "approval {id} is already resolved"
            ))),
            Err(e) => Err(e),
        };
    }
    get_approval(conn, id)
}

pub fn get_approval(conn: &Connection, id: &str) -> DbResult<Approval> {
    conn.query_row("SELECT * FROM approvals WHERE id = ?1", [id], row_approval)
        .optional()?
        .ok_or_else(|| DbError::NotFound(format!("approval {id}")))
}

pub fn pending_approvals(conn: &Connection, project_id: &str) -> DbResult<Vec<Approval>> {
    let mut stmt = conn.prepare(
        "SELECT * FROM approvals WHERE project_id = ?1 AND status = 'PENDING' ORDER BY created_at, id",
    )?;
    let rows = stmt.query_map([project_id], row_approval)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

// Standing permissions ---------------------------------------------------------------------

pub fn add_standing_permission(
    conn: &Connection,
    project_id: &str,
    role_key: &str,
    kind: ApprovalKind,
    pattern: &str,
    now: i64,
) -> DbResult<()> {
    conn.execute(
        "INSERT OR IGNORE INTO standing_permissions (project_id, role_key, kind, pattern, created_at)
         VALUES (?1,?2,?3,?4,?5)",
        params![project_id, role_key, kind.as_str(), pattern, now],
    )?;
    Ok(())
}

pub fn standing_permissions(
    conn: &Connection,
    project_id: &str,
) -> DbResult<Vec<StandingPermission>> {
    let mut stmt =
        conn.prepare("SELECT * FROM standing_permissions WHERE project_id = ?1 ORDER BY id")?;
    let rows = stmt.query_map([project_id], |row| {
        Ok(StandingPermission {
            id: row.get("id")?,
            project_id: row.get("project_id")?,
            role_key: row.get("role_key")?,
            kind: enum_col(row, "kind")?,
            pattern: row.get("pattern")?,
            created_at: row.get("created_at")?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

// Alerts -----------------------------------------------------------------------------------

fn row_alert(row: &Row<'_>) -> rusqlite::Result<Alert> {
    Ok(Alert {
        id: row.get("id")?,
        project_id: row.get("project_id")?,
        severity: enum_col(row, "severity")?,
        alert_type: row.get("alert_type")?,
        title: row.get("title")?,
        message: row.get("message")?,
        actions: json_col::<Vec<AlertAction>>(row, "actions_json")?,
        task_id: row.get("task_id")?,
        agent_id: row.get("agent_id")?,
        approval_id: row.get("approval_id")?,
        status: enum_col(row, "status")?,
        dedupe_key: row.get("dedupe_key")?,
        details: opt_json_col::<Value>(row, "details_json")?,
        created_at: row.get("created_at")?,
        resolved_at: row.get("resolved_at")?,
    })
}

/// Inserts an alert. Returns `false` when an open alert with the same dedupe key exists.
pub fn insert_alert(conn: &Connection, a: &Alert) -> DbResult<bool> {
    let n = conn.execute(
        "INSERT OR IGNORE INTO alerts (id, project_id, severity, alert_type, title, message, actions_json, details_json,
            task_id, agent_id, approval_id, status, dedupe_key, created_at, resolved_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15)",
        params![
            a.id,
            a.project_id,
            a.severity.as_str(),
            a.alert_type,
            a.title,
            a.message,
            to_json(&a.actions),
            opt_to_json(&a.details),
            a.task_id,
            a.agent_id,
            a.approval_id,
            a.status.as_str(),
            a.dedupe_key,
            a.created_at,
            a.resolved_at
        ],
    )?;
    Ok(n == 1)
}

pub fn set_alert_status(
    conn: &Connection,
    id: &str,
    status: AlertStatus,
    now: i64,
) -> DbResult<bool> {
    let n = conn.execute(
        "UPDATE alerts SET status=?2, resolved_at=?3 WHERE id=?1 AND status='OPEN'",
        params![id, status.as_str(), now],
    )?;
    Ok(n == 1)
}

pub fn get_alert(conn: &Connection, id: &str) -> DbResult<Alert> {
    conn.query_row("SELECT * FROM alerts WHERE id = ?1", [id], row_alert)
        .optional()?
        .ok_or_else(|| DbError::NotFound(format!("alert {id}")))
}

pub fn open_alerts(conn: &Connection, project_id: &str) -> DbResult<Vec<Alert>> {
    let mut stmt = conn.prepare(
        "SELECT * FROM alerts WHERE project_id = ?1 AND status = 'OPEN' ORDER BY created_at DESC, id",
    )?;
    let rows = stmt.query_map([project_id], row_alert)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn open_alert_by_key(
    conn: &Connection,
    project_id: &str,
    key: &str,
) -> DbResult<Option<Alert>> {
    Ok(conn
        .query_row(
            "SELECT * FROM alerts WHERE project_id = ?1 AND dedupe_key = ?2 AND status = 'OPEN'",
            params![project_id, key],
            row_alert,
        )
        .optional()?)
}

/// When the last alert with this key was raised (any status), for cooldowns.
pub fn last_alert_time(conn: &Connection, project_id: &str, key: &str) -> DbResult<Option<i64>> {
    Ok(conn.query_row(
        "SELECT MAX(created_at) FROM alerts WHERE project_id = ?1 AND dedupe_key = ?2",
        params![project_id, key],
        |r| r.get(0),
    )?)
}

pub fn recent_alerts(conn: &Connection, project_id: &str, limit: u32) -> DbResult<Vec<Alert>> {
    let mut stmt = conn.prepare(
        "SELECT * FROM alerts WHERE project_id = ?1 ORDER BY created_at DESC, id LIMIT ?2",
    )?;
    let rows = stmt.query_map(params![project_id, i64::from(limit)], row_alert)?;
    Ok(rows.collect::<Result<_, _>>()?)
}
