//! Sam's projections (plan P1.8): burn rate over the last 10 minutes, time until the soft
//! warning, and a finish-cost range from remaining tasks × cost per task per role.

use std::collections::HashMap;

use office_protocol::*;

/// Window for the burn rate.
pub const BURN_WINDOW_MS: i64 = 10 * 60_000;
/// Cost assumed per task when nothing of its role (or anything at all) has finished yet.
pub const DEFAULT_TASK_COST_USD: f64 = 0.15;

/// Spend over the last 10 minutes, scaled to an hour.
pub fn burn_per_hour(ledger: &[LedgerEntry], now: i64) -> f64 {
    let spent: f64 = ledger
        .iter()
        .filter(|e| e.timestamp > now - BURN_WINDOW_MS && e.timestamp <= now)
        .map(|e| e.cost_usd)
        .sum();
    spent * (3_600_000.0 / BURN_WINDOW_MS as f64)
}

/// Finish-cost range and soft-warning ETA.
pub fn projection(
    ledger: &[LedgerEntry],
    tasks: &[Task],
    spent_usd: f64,
    limit_usd: f64,
    warn_fraction: f64,
    now: i64,
) -> Projection {
    let work: Vec<&Task> = tasks.iter().filter(|t| t.kind == TaskKind::Work).collect();
    // Average cost of finished tasks, per role and overall.
    let mut per_role: HashMap<&str, (f64, u32)> = HashMap::new();
    let (mut total, mut count) = (0.0, 0u32);
    for t in work
        .iter()
        .filter(|t| t.status == TaskStatus::Done && t.spent_usd > 0.0)
    {
        let e = per_role.entry(t.assigned_role.as_str()).or_default();
        e.0 += t.spent_usd;
        e.1 += 1;
        total += t.spent_usd;
        count += 1;
    }
    let overall = if count > 0 {
        total / f64::from(count)
    } else {
        DEFAULT_TASK_COST_USD
    };
    let mut remaining_cost = 0.0;
    let mut risk = 0.0;
    let mut remaining = 0u32;
    for t in work.iter().filter(|t| t.status != TaskStatus::Done) {
        remaining += 1;
        let avg = per_role
            .get(t.assigned_role.as_str())
            .map(|(sum, n)| sum / f64::from(*n))
            .unwrap_or(overall);
        // What is already spent on an open task counts against its estimate.
        let left = (avg - t.spent_usd).max(avg * 0.25);
        remaining_cost += left;
        if t.rework_count > 0 || t.status == TaskStatus::Blocked {
            risk += avg * 0.5 * f64::from(t.rework_count.max(1));
        }
    }
    let estimate = spent_usd + remaining_cost;
    let burn = burn_per_hour(ledger, now);
    let warn_at = limit_usd * warn_fraction;
    let soft_warning_eta_ms = if burn > 0.0 && spent_usd < warn_at {
        Some(((warn_at - spent_usd) / burn * 3_600_000.0) as i64)
    } else {
        None
    };
    Projection {
        finish_low_usd: round2(estimate * 0.95),
        finish_high_usd: round2(estimate * 1.08 + risk),
        soft_warning_eta_ms,
        remaining_tasks: remaining,
    }
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use office_protocol::samples;

    fn entry(ts: i64, cost: f64) -> LedgerEntry {
        LedgerEntry {
            timestamp: ts,
            cost_usd: cost,
            ..samples::ledger_entry()
        }
    }

    #[test]
    fn burn_rate_and_eta_match_the_golden_live_checkpoint() {
        // $0.76 in the last 10 minutes → $4.56/h; 80 % of $5 is $4.00; $1.42 spent → ~34 min.
        let now = 1_000_000_000;
        let ledger = vec![
            entry(now - 11 * 60_000, 0.66),
            entry(now - 9 * 60_000, 0.40),
            entry(now - 60_000, 0.36),
        ];
        let burn = burn_per_hour(&ledger, now);
        assert!((burn - 4.56).abs() < 1e-9, "{burn}");
        let p = projection(&ledger, &[], 1.42, 5.0, 0.8, now);
        let eta_min = p.soft_warning_eta_ms.unwrap() as f64 / 60_000.0;
        assert!((eta_min - 33.9).abs() < 0.2, "{eta_min}");
    }

    #[test]
    fn finish_range_uses_cost_per_role() {
        let mut done = samples::task();
        done.status = TaskStatus::Done;
        done.spent_usd = 0.20;
        let mut open = samples::task();
        open.id = "open".into();
        open.spent_usd = 0.0;
        let p = projection(&[], &[done, open], 1.0, 5.0, 0.8, 0);
        assert_eq!(p.remaining_tasks, 1);
        assert!(
            p.finish_low_usd >= 1.0 && p.finish_low_usd < p.finish_high_usd,
            "{p:?}"
        );
        assert!((p.finish_low_usd - 1.14).abs() < 0.01, "{p:?}");
    }
}
