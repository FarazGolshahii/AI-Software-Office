//! SQLite (WAL mode) persistence for the office (plan P1.2).
//!
//! - One **writer thread** owns the only read-write connection; every write is a closure run
//!   inside an `IMMEDIATE` transaction there, so writes never contend (`SQLITE_BUSY` free).
//! - A small **read pool** of read-only connections serves queries concurrently (WAL).
//! - Repositories are plain functions over `&Connection`, one module per aggregate.
//! - Pragmas: `journal_mode=WAL`, `synchronous=NORMAL`, `busy_timeout=5000`, `foreign_keys=ON`;
//!   `auto_vacuum=INCREMENTAL` so the 7-day tool-log vacuum returns space.
//! - `PRAGMA integrity_check` runs at open (CHAOS-01).
//!
//! The per-workspace code index (sqlite-vec, ADR-0024) joins in P4.1.

pub mod agents;
pub mod config;
pub mod decisions;
pub mod events;
pub mod money;
pub mod projects;
pub mod tasks;
pub mod wiki;
pub mod work;

mod error;
mod migrations;
mod sql;

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;

pub use error::{DbError, DbResult};
pub use rusqlite::{Connection, Transaction, params};

type Job = Box<dyn FnOnce(&mut Connection) + Send>;

/// Number of read-only connections in the pool.
const READERS: usize = 3;

/// Handle to the office database. Cheap to clone.
#[derive(Clone)]
pub struct Db {
    inner: Arc<Inner>,
}

struct Inner {
    path: PathBuf,
    writer: Mutex<Option<mpsc::Sender<Job>>>,
    writer_thread: Mutex<Option<JoinHandle<()>>>,
    readers: Mutex<Vec<Connection>>,
    reader_ready: Condvar,
}

impl Db {
    /// Opens (or creates) the database, migrates it to the latest schema and checks integrity.
    pub fn open(path: impl AsRef<Path>) -> DbResult<Db> {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| DbError::Io(e.to_string()))?;
        }
        let mut writer = Connection::open(&path)?;
        let fresh = migrations::is_fresh(&writer)?;
        if fresh {
            // Must precede the first table.
            writer.execute_batch("PRAGMA auto_vacuum = INCREMENTAL;")?;
        }
        configure(&writer, false)?;
        let check: String = writer.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
        if check != "ok" {
            return Err(DbError::Corrupt(check));
        }
        migrations::migrate(&mut writer)?;

        let mut readers = Vec::with_capacity(READERS);
        for _ in 0..READERS {
            let conn = Connection::open_with_flags(
                &path,
                rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY
                    | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX
                    | rusqlite::OpenFlags::SQLITE_OPEN_URI,
            )?;
            configure(&conn, true)?;
            readers.push(conn);
        }

        let (tx, rx) = mpsc::channel::<Job>();
        let thread = std::thread::Builder::new()
            .name("office-db-writer".into())
            .spawn(move || {
                let mut conn = writer;
                while let Ok(job) = rx.recv() {
                    job(&mut conn);
                }
                // Channel closed: flush the WAL into the main file before exiting.
                if let Err(e) = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);") {
                    tracing::warn!("final WAL checkpoint failed: {e}");
                }
            })
            .map_err(|e| DbError::Io(e.to_string()))?;

        Ok(Db {
            inner: Arc::new(Inner {
                path,
                writer: Mutex::new(Some(tx)),
                writer_thread: Mutex::new(Some(thread)),
                readers: Mutex::new(readers),
                reader_ready: Condvar::new(),
            }),
        })
    }

    /// Path of the database file.
    pub fn path(&self) -> &Path {
        &self.inner.path
    }

    fn submit(&self, job: Job) -> DbResult<()> {
        let guard = self.inner.writer.lock().map_err(|_| DbError::Closed)?;
        let sender = guard.as_ref().ok_or(DbError::Closed)?;
        sender.send(job).map_err(|_| DbError::Closed)
    }

    /// Runs `f` in an `IMMEDIATE` transaction on the writer thread and commits it.
    pub async fn write<R, F>(&self, f: F) -> DbResult<R>
    where
        R: Send + 'static,
        F: FnOnce(&Transaction<'_>) -> DbResult<R> + Send + 'static,
    {
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.submit(Box::new(move |conn| {
            let _ = tx.send(run_tx(conn, f));
        }))?;
        rx.await.map_err(|_| DbError::Closed)?
    }

    /// Blocking variant of [`Db::write`] for synchronous callers (startup, tests, tools).
    pub fn write_blocking<R, F>(&self, f: F) -> DbResult<R>
    where
        R: Send + 'static,
        F: FnOnce(&Transaction<'_>) -> DbResult<R> + Send + 'static,
    {
        let (tx, rx) = mpsc::channel();
        self.submit(Box::new(move |conn| {
            let _ = tx.send(run_tx(conn, f));
        }))?;
        rx.recv().map_err(|_| DbError::Closed)?
    }

    /// Runs `f` on a pooled read-only connection, off the async runtime.
    pub async fn read<R, F>(&self, f: F) -> DbResult<R>
    where
        R: Send + 'static,
        F: FnOnce(&Connection) -> DbResult<R> + Send + 'static,
    {
        let db = self.clone();
        tokio::task::spawn_blocking(move || db.read_blocking(f))
            .await
            .map_err(|e| DbError::Io(format!("reader task failed: {e}")))?
    }

    /// Runs `f` on a pooled read-only connection on this thread.
    pub fn read_blocking<R, F>(&self, f: F) -> DbResult<R>
    where
        F: FnOnce(&Connection) -> DbResult<R>,
    {
        let conn = {
            let mut pool = self.inner.readers.lock().map_err(|_| DbError::Closed)?;
            loop {
                if let Some(conn) = pool.pop() {
                    break conn;
                }
                pool = self
                    .inner
                    .reader_ready
                    .wait(pool)
                    .map_err(|_| DbError::Closed)?;
            }
        };
        let result = f(&conn);
        if let Ok(mut pool) = self.inner.readers.lock() {
            pool.push(conn);
            self.inner.reader_ready.notify_one();
        }
        result
    }

    /// `PRAGMA integrity_check`: `"ok"` for a healthy database.
    pub fn integrity_check(&self) -> DbResult<String> {
        self.read_blocking(|c| Ok(c.query_row("PRAGMA integrity_check", [], |r| r.get(0))?))
    }

    /// Flushes the WAL into the main file (graceful shutdown).
    pub async fn checkpoint(&self) -> DbResult<()> {
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.submit(Box::new(move |conn| {
            let _ = tx.send(
                conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
                    .map_err(DbError::from),
            );
        }))?;
        rx.await.map_err(|_| DbError::Closed)?
    }

    /// Deletes tool logs older than `retention_days` and returns their space (security spec §7).
    pub async fn vacuum_tool_logs(&self, retention_days: u32, now_ms: i64) -> DbResult<usize> {
        let cutoff = now_ms - i64::from(retention_days) * 86_400_000;
        let deleted = self
            .write(move |tx| {
                Ok(tx.execute("DELETE FROM tool_logs WHERE created_at < ?1", [cutoff])?)
            })
            .await?;
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.submit(Box::new(move |conn| {
            let _ = tx.send(
                conn.execute_batch("PRAGMA incremental_vacuum;")
                    .map_err(DbError::from),
            );
        }))?;
        rx.await.map_err(|_| DbError::Closed)??;
        Ok(deleted)
    }

    /// Stops the writer after the queued writes, checkpoints the WAL and waits for it.
    pub fn close(&self) {
        if let Ok(mut writer) = self.inner.writer.lock() {
            writer.take();
        }
        if let Ok(mut thread) = self.inner.writer_thread.lock()
            && let Some(handle) = thread.take()
        {
            let _ = handle.join();
        }
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        if let Ok(mut writer) = self.writer.lock() {
            writer.take();
        }
        if let Ok(mut thread) = self.writer_thread.lock()
            && let Some(handle) = thread.take()
        {
            let _ = handle.join();
        }
    }
}

fn run_tx<R>(
    conn: &mut Connection,
    f: impl FnOnce(&Transaction<'_>) -> DbResult<R>,
) -> DbResult<R> {
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    match f(&tx) {
        Ok(value) => {
            tx.commit()?;
            Ok(value)
        }
        Err(e) => {
            // Dropping the transaction rolls it back.
            drop(tx);
            Err(e)
        }
    }
}

fn configure(conn: &Connection, read_only: bool) -> DbResult<()> {
    conn.busy_timeout(std::time::Duration::from_millis(5000))?;
    if read_only {
        conn.execute_batch(
            "PRAGMA foreign_keys = ON; PRAGMA query_only = ON; PRAGMA cache_size = -1024;",
        )?;
    } else {
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA foreign_keys = ON;
             PRAGMA cache_size = -2048;
             PRAGMA temp_store = MEMORY;",
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn opens_migrates_and_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open(dir.path().join("office.db")).unwrap();
        assert_eq!(db.integrity_check().unwrap(), "ok");
        let mode: String = db
            .read(|c| Ok(c.query_row("PRAGMA journal_mode", [], |r| r.get(0))?))
            .await
            .unwrap();
        assert_eq!(mode, "wal");
        let n = db
            .write(|tx| {
                tx.execute(
                    "INSERT INTO app_settings (key, value_json, updated_at) VALUES ('x', '1', 1)",
                    [],
                )?;
                Ok(7)
            })
            .await
            .unwrap();
        assert_eq!(n, 7);
        let v: String = db
            .read(|c| {
                Ok(c.query_row(
                    "SELECT value_json FROM app_settings WHERE key='x'",
                    [],
                    |r| r.get(0),
                )?)
            })
            .await
            .unwrap();
        assert_eq!(v, "1");
    }

    #[tokio::test]
    async fn failed_write_rolls_back() {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open(dir.path().join("office.db")).unwrap();
        let r: DbResult<()> = db
            .write(|tx| {
                tx.execute(
                    "INSERT INTO app_settings (key, value_json, updated_at) VALUES ('y', '1', 1)",
                    [],
                )?;
                Err(DbError::Invalid("nope".into()))
            })
            .await;
        assert!(r.is_err());
        let count: i64 = db
            .read(|c| {
                Ok(
                    c.query_row("SELECT COUNT(*) FROM app_settings WHERE key='y'", [], |r| {
                        r.get(0)
                    })?,
                )
            })
            .await
            .unwrap();
        assert_eq!(count, 0);
    }

    #[test]
    fn reopen_keeps_data_and_schema_version() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("office.db");
        {
            let db = Db::open(&path).unwrap();
            db.write_blocking(|tx| {
                tx.execute(
                    "INSERT INTO app_settings (key, value_json, updated_at) VALUES ('z', '2', 1)",
                    [],
                )?;
                Ok(())
            })
            .unwrap();
            db.close();
        }
        let db = Db::open(&path).unwrap();
        let v: String = db
            .read_blocking(|c| {
                Ok(c.query_row(
                    "SELECT value_json FROM app_settings WHERE key='z'",
                    [],
                    |r| r.get(0),
                )?)
            })
            .unwrap();
        assert_eq!(v, "2");
        let version: i64 = db
            .read_blocking(|c| Ok(c.query_row("PRAGMA user_version", [], |r| r.get(0))?))
            .unwrap();
        assert_eq!(version, migrations::LATEST);
    }
}
