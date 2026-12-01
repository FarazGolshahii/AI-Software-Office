//! Schema migrations, tracked in `PRAGMA user_version`.
//!
//! Each migration runs once, in order, inside one transaction. Schema v1 is the fresh baseline
//! of plan §4.1 (SQLite cannot `ALTER` a `CHECK`, so v1 folds the amendments in).

use rusqlite::Connection;

use crate::DbResult;

const MIGRATIONS: &[&str] = &[include_str!("../migrations/0001_schema_v1.sql")];

/// The schema version a fully migrated database reports.
pub const LATEST: i64 = MIGRATIONS.len() as i64;

/// True when the file has no tables yet.
pub fn is_fresh(conn: &Connection) -> DbResult<bool> {
    let count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table'",
        [],
        |r| r.get(0),
    )?;
    Ok(count == 0)
}

/// Applies every pending migration.
pub fn migrate(conn: &mut Connection) -> DbResult<()> {
    let current: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if current > LATEST {
        return Err(crate::DbError::Invalid(format!(
            "database schema v{current} is newer than this build (v{LATEST})"
        )));
    }
    for (index, sql) in MIGRATIONS.iter().enumerate().skip(current as usize) {
        let version = index as i64 + 1;
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.execute_batch(&format!("PRAGMA user_version = {version};"))?;
        tx.commit()?;
        tracing::info!("database migrated to schema v{version}");
    }
    Ok(())
}
