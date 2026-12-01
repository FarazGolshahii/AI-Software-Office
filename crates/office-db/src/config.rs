//! App settings, providers and the command policy.

use office_protocol::{
    CommandPolicyRule, PolicyTier, Provider, ProviderKind, ProviderStatus, RuleSource,
};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::sql::{bool_col, enum_col, json_col, to_json};
use crate::{DbError, DbResult};

// App settings -----------------------------------------------------------------------------

/// Reads a setting, falling back to `default` when it is absent or unreadable.
pub fn get_setting<T: DeserializeOwned>(conn: &Connection, key: &str, default: T) -> DbResult<T> {
    let text: Option<String> = conn
        .query_row(
            "SELECT value_json FROM app_settings WHERE key = ?1",
            [key],
            |r| r.get(0),
        )
        .optional()?;
    Ok(text
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or(default))
}

pub fn set_setting<T: Serialize + ?Sized>(
    conn: &Connection,
    key: &str,
    value: &T,
    now: i64,
) -> DbResult<()> {
    conn.execute(
        "INSERT INTO app_settings (key, value_json, updated_at) VALUES (?1,?2,?3)
         ON CONFLICT(key) DO UPDATE SET value_json=excluded.value_json, updated_at=excluded.updated_at",
        params![key, to_json(value), now],
    )?;
    Ok(())
}

pub fn all_settings(conn: &Connection) -> DbResult<Vec<(String, serde_json::Value)>> {
    let mut stmt = conn.prepare("SELECT key, value_json FROM app_settings ORDER BY key")?;
    let rows = stmt.query_map([], |r| {
        let key: String = r.get(0)?;
        let text: String = r.get(1)?;
        Ok((
            key,
            serde_json::from_str(&text).unwrap_or(serde_json::Value::Null),
        ))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

// Providers --------------------------------------------------------------------------------

fn row_provider(row: &Row<'_>) -> rusqlite::Result<Provider> {
    Ok(Provider {
        id: row.get("id")?,
        kind: enum_col::<ProviderKind>(row, "kind")?,
        display_name: row.get("display_name")?,
        base_url: row.get("base_url")?,
        key_ref: row.get("key_ref")?,
        status: enum_col::<ProviderStatus>(row, "status")?,
        last_tested_at: row.get("last_tested_at")?,
        models: json_col(row, "models_json")?,
    })
}

pub fn upsert_provider(conn: &Connection, p: &Provider) -> DbResult<()> {
    conn.execute(
        "INSERT INTO providers (id, kind, display_name, base_url, key_ref, status, models_json, last_tested_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8)
         ON CONFLICT(id) DO UPDATE SET kind=excluded.kind, display_name=excluded.display_name,
            base_url=excluded.base_url, key_ref=excluded.key_ref, status=excluded.status,
            models_json=excluded.models_json, last_tested_at=excluded.last_tested_at",
        params![
            p.id,
            p.kind.as_str(),
            p.display_name,
            p.base_url,
            p.key_ref,
            p.status.as_str(),
            to_json(&p.models),
            p.last_tested_at
        ],
    )?;
    Ok(())
}

pub fn providers(conn: &Connection) -> DbResult<Vec<Provider>> {
    let mut stmt = conn.prepare("SELECT * FROM providers ORDER BY id")?;
    let rows = stmt.query_map([], row_provider)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn provider(conn: &Connection, id: &str) -> DbResult<Provider> {
    conn.query_row("SELECT * FROM providers WHERE id = ?1", [id], row_provider)
        .optional()?
        .ok_or_else(|| DbError::NotFound(format!("provider {id}")))
}

// Command policy ---------------------------------------------------------------------------

pub fn policy_rules(conn: &Connection) -> DbResult<Vec<CommandPolicyRule>> {
    let mut stmt = conn.prepare("SELECT * FROM command_policy ORDER BY tier, id")?;
    let rows = stmt.query_map([], |row| {
        Ok(CommandPolicyRule {
            id: row.get("id")?,
            tier: enum_col::<PolicyTier>(row, "tier")?,
            pattern: row.get("pattern")?,
            locked: bool_col(row, "locked")?,
            source: enum_col::<RuleSource>(row, "source")?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Adds a user allow / ask rule. Deny rules are locked and cannot be added or removed.
pub fn add_policy_rule(conn: &Connection, tier: PolicyTier, pattern: &str) -> DbResult<i64> {
    if tier == PolicyTier::Deny {
        return Err(DbError::Invalid("the deny list is locked".into()));
    }
    let pattern = pattern.trim();
    if pattern.is_empty() {
        return Err(DbError::Invalid("empty policy pattern".into()));
    }
    conn.execute(
        "INSERT OR IGNORE INTO command_policy (tier, pattern, locked, source) VALUES (?1, ?2, 0, 'USER')",
        params![tier.as_str(), pattern],
    )?;
    Ok(conn.query_row(
        "SELECT id FROM command_policy WHERE tier = ?1 AND pattern = ?2",
        params![tier.as_str(), pattern],
        |r| r.get(0),
    )?)
}

/// Removes an unlocked rule.
pub fn remove_policy_rule(conn: &Connection, id: i64) -> DbResult<()> {
    let n = conn.execute(
        "DELETE FROM command_policy WHERE id = ?1 AND locked = 0",
        [id],
    )?;
    if n == 0 {
        return Err(DbError::Invalid(format!(
            "policy rule {id} is locked or missing"
        )));
    }
    Ok(())
}
