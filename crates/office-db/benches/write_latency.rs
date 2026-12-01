//! P1.2 benchmark: p99 latency of a task + ledger commit (QA SLA: ≤ 1.5 ms pass, 3.0 ms warning,
//! > 5.0 ms hard failure). Run with `cargo bench -p office-db`; exits non-zero above the hard limit.
//!
//! Each sample is one realistic write transaction through the writer thread: a ledger row, the
//! project's running spend and an event, as the engine commits after every model call.

use std::time::Instant;

use office_db::*;
use office_protocol::*;

const WARMUP: usize = 200;
const SAMPLES: usize = 5_000;

fn main() {
    let dir = std::env::var_os("OFFICE_BENCH_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("office-bench-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let db = Db::open(dir.join("office.db")).unwrap();
    let mut project = samples::project();
    project.workspace_path = dir.display().to_string();
    let mut agent = samples::agent();
    agent.current_task_id = None;
    let (p, a) = (project.clone(), agent.clone());
    db.write_blocking(move |tx| {
        projects::insert(tx, &p)?;
        agents::insert(tx, &a, "")?;
        Ok(())
    })
    .unwrap();

    let mut times = Vec::with_capacity(SAMPLES);
    for i in 0..(WARMUP + SAMPLES) {
        let mut entry = samples::ledger_entry();
        entry.project_id = project.id.clone();
        entry.agent_id = agent.id.clone();
        entry.task_id = None;
        entry.turn_id = None;
        entry.timestamp = i as i64;
        let pid = project.id.clone();
        let start = Instant::now();
        db.write_blocking(move |tx| {
            money::insert_entry(tx, &entry)?;
            projects::add_spent(tx, &pid, entry.cost_usd, entry.timestamp)?;
            office_db::events::append(
                tx,
                Some(&pid),
                entry.timestamp,
                "LedgerEntry",
                &entry.agent_id,
                "{}",
            )?;
            Ok(())
        })
        .unwrap();
        if i >= WARMUP {
            times.push(start.elapsed().as_secs_f64() * 1e3);
        }
    }
    db.close();
    let _ = std::fs::remove_dir_all(&dir);

    times.sort_by(f64::total_cmp);
    let q = |p: f64| times[((times.len() - 1) as f64 * p).round() as usize];
    let (p50, p95, p99) = (q(0.50), q(0.95), q(0.99));
    let verdict = if p99 <= 1.5 {
        "pass"
    } else if p99 <= 3.0 {
        "warning"
    } else if p99 <= 5.0 {
        "fail band (above warning)"
    } else {
        "HARD FAIL"
    };
    println!(
        "sqlite WAL write (ledger + spend + event), n={SAMPLES}: p50 {p50:.3} ms, p95 {p95:.3} ms, p99 {p99:.3} ms -> {verdict}"
    );
    if p99 > 5.0 {
        std::process::exit(1);
    }
}
