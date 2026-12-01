//! S4, fallback candidate: `sqlite-vec` inside the SQLite the daemon ships anyway.
//!
//! Builds a `vec0` table of N random 384-dimension vectors (the bge-small-en-v1.5 width)
//! in a WAL database file and times top-10 cosine queries.
//!
//! Usage: `s4-sqlite-vec <dir>`. Built without the `vec` feature, it is the size baseline
//! (plain rusqlite) and only prints the SQLite version.

use std::path::Path;
use std::time::{Duration, Instant};

use rusqlite::Connection;

#[cfg(feature = "vec")]
const DIM: usize = 384;

fn main() -> rusqlite::Result<()> {
    let dir = std::env::args().nth(1).unwrap_or_else(|| ".".into());
    let conn = Connection::open_in_memory()?;
    let version: String = conn.query_row("select sqlite_version()", [], |r| r.get(0))?;
    println!("SQLite {version}; {}", memstat::now());
    #[cfg(feature = "vec")]
    {
        register();
        for n in [2_500, 10_000, 50_000] {
            bench(Path::new(&dir), n)?;
        }
    }
    let _ = Path::new(&dir);
    Ok(())
}

#[cfg(feature = "vec")]
fn register() {
    // SAFETY: sqlite3_vec_init has the extension entry-point signature that
    // sqlite3_auto_extension expects; registering it once before opening connections.
    unsafe {
        type EntryPoint = unsafe extern "C" fn(
            *mut rusqlite::ffi::sqlite3,
            *mut *mut std::os::raw::c_char,
            *const rusqlite::ffi::sqlite3_api_routines,
        ) -> std::os::raw::c_int;
        let init: EntryPoint = std::mem::transmute(sqlite_vec::sqlite3_vec_init as *const ());
        rusqlite::ffi::sqlite3_auto_extension(Some(init));
    }
}

#[cfg(feature = "vec")]
fn bench(dir: &Path, n: usize) -> rusqlite::Result<()> {
    let path = dir.join(format!("vec-{n}.db"));
    let _ = std::fs::remove_file(&path);
    let mut conn = Connection::open(&path)?;
    conn.pragma_update(None, "journal_mode", "wal")?;
    let vec_version: String = conn.query_row("select vec_version()", [], |r| r.get(0))?;
    conn.execute_batch(&format!(
        "create virtual table chunks using vec0(embedding float[{DIM}] distance_metric=cosine)"
    ))?;

    let mut rng = XorShift(0x9e37_79b9_7f4a_7c15 ^ n as u64);
    let t = Instant::now();
    let tx = conn.transaction()?;
    {
        let mut insert = tx.prepare("insert into chunks(rowid, embedding) values (?1, ?2)")?;
        for id in 0..n {
            insert.execute(rusqlite::params![id as i64, rng.unit_vector_bytes()])?;
        }
    }
    tx.commit()?;
    let insert_ms = ms(t.elapsed());

    let mut query = conn.prepare(
        "select rowid, distance from chunks where embedding match ?1 and k = 10 order by distance",
    )?;
    let mut samples = Vec::new();
    for i in 0..120 {
        let probe = rng.unit_vector_bytes();
        let t = Instant::now();
        let hits: Vec<(i64, f64)> = query
            .query_map([probe], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let elapsed = t.elapsed();
        assert_eq!(hits.len(), 10);
        if i >= 20 {
            samples.push(ms(elapsed)); // the first 20 warm the page cache
        }
    }
    samples.sort_by(f64::total_cmp);
    let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0)
        + std::fs::metadata(path.with_extension("db-wal"))
            .map(|m| m.len())
            .unwrap_or(0);
    println!(
        "sqlite-vec {vec_version}: {n:>6} vectors | insert {insert_ms:>7.0} ms | top-10 p50 {:>6.2} ms, p95 {:>6.2} ms | file {:.1} MB | {}",
        samples[samples.len() / 2],
        samples[samples.len() * 95 / 100],
        size as f64 / 1e6,
        memstat::now()
    );
    Ok(())
}

/// Small deterministic PRNG, to avoid a dependency.
#[cfg(feature = "vec")]
struct XorShift(u64);

#[cfg(feature = "vec")]
impl XorShift {
    fn next_f32(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32 - 0.5
    }

    fn unit_vector_bytes(&mut self) -> Vec<u8> {
        let v: Vec<f32> = (0..DIM).map(|_| self.next_f32()).collect();
        let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        v.iter().flat_map(|x| (x / norm).to_le_bytes()).collect()
    }
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1e3
}
