//! The token ledger and the editable pricing table.

use office_protocol::{
    AgentSpend, LedgerEntry, LedgerPurpose, ModelPrice, ModelSpend, ProviderKind, RuleSource,
};
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::DbResult;
use crate::sql::{bool_col, enum_col};

fn row_entry(row: &Row<'_>) -> rusqlite::Result<LedgerEntry> {
    Ok(LedgerEntry {
        id: row.get("id")?,
        project_id: row.get("project_id")?,
        agent_id: row.get("agent_id")?,
        task_id: row.get("task_id")?,
        turn_id: row.get("turn_id")?,
        purpose: enum_col::<LedgerPurpose>(row, "purpose")?,
        model_id: row.get("model_id")?,
        is_fallback: bool_col(row, "is_fallback")?,
        prompt_tokens: row.get::<_, i64>("prompt_tokens")? as u64,
        cached_tokens: row.get::<_, i64>("cached_tokens")? as u64,
        completion_tokens: row.get::<_, i64>("completion_tokens")? as u64,
        cost_usd: row.get("cost_usd")?,
        timestamp: row.get("timestamp")?,
    })
}

/// Appends a ledger row and returns its id.
pub fn insert_entry(conn: &Connection, e: &LedgerEntry) -> DbResult<i64> {
    conn.execute(
        "INSERT INTO token_ledger (project_id, agent_id, task_id, turn_id, purpose, model_id, is_fallback,
            prompt_tokens, cached_tokens, completion_tokens, cost_usd, timestamp)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
        params![
            e.project_id,
            e.agent_id,
            e.task_id,
            e.turn_id,
            e.purpose.as_str(),
            e.model_id,
            e.is_fallback,
            e.prompt_tokens as i64,
            e.cached_tokens as i64,
            e.completion_tokens as i64,
            e.cost_usd,
            e.timestamp
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

/// A page of the ledger, newest first, before `before_id` when given.
pub fn page(
    conn: &Connection,
    project_id: &str,
    before_id: Option<i64>,
    limit: u32,
) -> DbResult<Vec<LedgerEntry>> {
    let mut stmt = conn.prepare(
        "SELECT * FROM token_ledger WHERE project_id = ?1 AND id < ?2 ORDER BY id DESC LIMIT ?3",
    )?;
    let rows = stmt.query_map(
        params![project_id, before_id.unwrap_or(i64::MAX), i64::from(limit)],
        row_entry,
    )?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Every ledger row of a project, oldest first (CSV export, projections).
pub fn all(conn: &Connection, project_id: &str) -> DbResult<Vec<LedgerEntry>> {
    let mut stmt = conn.prepare("SELECT * FROM token_ledger WHERE project_id = ?1 ORDER BY id")?;
    let rows = stmt.query_map([project_id], row_entry)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Ledger rows since `since_ms`, oldest first (burn rate window).
pub fn since(conn: &Connection, project_id: &str, since_ms: i64) -> DbResult<Vec<LedgerEntry>> {
    let mut stmt = conn.prepare(
        "SELECT * FROM token_ledger WHERE project_id = ?1 AND timestamp >= ?2 ORDER BY id",
    )?;
    let rows = stmt.query_map(params![project_id, since_ms], row_entry)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Sum of costs since `since_ms`.
pub fn spent_since(conn: &Connection, project_id: &str, since_ms: i64) -> DbResult<f64> {
    Ok(conn.query_row(
        "SELECT COALESCE(SUM(cost_usd), 0) FROM token_ledger WHERE project_id = ?1 AND timestamp >= ?2",
        params![project_id, since_ms],
        |r| r.get(0),
    )?)
}

pub fn by_agent(conn: &Connection, project_id: &str) -> DbResult<Vec<AgentSpend>> {
    let mut stmt = conn.prepare(
        "SELECT agent_id, SUM(cost_usd) AS spent FROM token_ledger WHERE project_id = ?1
         GROUP BY agent_id ORDER BY spent DESC, agent_id",
    )?;
    let rows = stmt.query_map([project_id], |r| {
        Ok(AgentSpend {
            agent_id: r.get(0)?,
            spent_usd: r.get(1)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn by_model(conn: &Connection, project_id: &str) -> DbResult<Vec<ModelSpend>> {
    let mut stmt = conn.prepare(
        "SELECT model_id, SUM(cost_usd) AS spent FROM token_ledger WHERE project_id = ?1
         GROUP BY model_id ORDER BY spent DESC, model_id",
    )?;
    let rows = stmt.query_map([project_id], |r| {
        Ok(ModelSpend {
            model_id: r.get(0)?,
            spent_usd: r.get(1)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn row_price(row: &Row<'_>) -> rusqlite::Result<ModelPrice> {
    Ok(ModelPrice {
        model_id: row.get("model_id")?,
        provider_kind: enum_col::<ProviderKind>(row, "provider_kind")?,
        input_per_mtok: row.get("input_per_mtok")?,
        cached_input_per_mtok: row.get("cached_input_per_mtok")?,
        output_per_mtok: row.get("output_per_mtok")?,
        updated_at: row.get("updated_at")?,
        source: enum_col::<RuleSource>(row, "source")?,
    })
}

pub fn prices(conn: &Connection) -> DbResult<Vec<ModelPrice>> {
    let mut stmt = conn.prepare("SELECT * FROM model_pricing ORDER BY model_id")?;
    let rows = stmt.query_map([], row_price)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn price(conn: &Connection, model_id: &str) -> DbResult<Option<ModelPrice>> {
    Ok(conn
        .query_row(
            "SELECT * FROM model_pricing WHERE model_id = ?1",
            [model_id],
            row_price,
        )
        .optional()?)
}

pub fn upsert_price(conn: &Connection, p: &ModelPrice) -> DbResult<()> {
    conn.execute(
        "INSERT INTO model_pricing (model_id, provider_kind, input_per_mtok, cached_input_per_mtok, output_per_mtok, updated_at, source)
         VALUES (?1,?2,?3,?4,?5,?6,?7)
         ON CONFLICT(model_id) DO UPDATE SET provider_kind=excluded.provider_kind,
            input_per_mtok=excluded.input_per_mtok, cached_input_per_mtok=excluded.cached_input_per_mtok,
            output_per_mtok=excluded.output_per_mtok, updated_at=excluded.updated_at, source=excluded.source",
        params![
            p.model_id,
            p.provider_kind.as_str(),
            p.input_per_mtok,
            p.cached_input_per_mtok,
            p.output_per_mtok,
            p.updated_at,
            p.source.as_str()
        ],
    )?;
    Ok(())
}
