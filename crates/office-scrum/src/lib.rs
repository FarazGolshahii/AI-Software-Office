//! Scrum Master intelligence (plan P1.8, pulled forward from Phase 4 because the HUD needs it).
//!
//! - Specs: `docs/technical_prd.md` §4.4; `docs/implementation_plan.md` steps P1.8 and P4.2.
//! - [`rules`]: the 2-second deterministic checks, at no token cost — idle starvation,
//!   bottlenecks, failure loops. Each condition has a dedupe key; the engine raises an alert when
//!   it appears (after a cooldown) and resolves it when it clears.
//! - [`projection`]: burn rate over the last 10 minutes, time to the soft warning, and a
//!   finish-cost range from the remaining tasks × cost per task per role.
//! - [`briefing`]: Sam's status briefing (rules-only; a model may polish it later, P4.2).
//! - [`decision_log`]: the `docs/DECISION_LOG.md` writer.
//!
//! Everything here is pure: the engine owns the clock, the state and persistence.

pub mod briefing;
pub mod decision_log;
pub mod projection;
pub mod rules;

pub use briefing::briefing;
pub use decision_log::{DecisionEntry, DecisionLog};
pub use projection::{burn_per_hour, projection};
pub use rules::{AlertSpec, RuleConfig, Telemetry, evaluate};

/// Formats epoch milliseconds as local `HH:MM` (activity, decision log).
pub fn clock(ms: i64) -> String {
    use chrono::TimeZone;
    chrono::Local
        .timestamp_millis_opt(ms)
        .single()
        .map(|t| t.format("%H:%M").to_string())
        .unwrap_or_else(|| "--:--".to_owned())
}

/// Money as the design writes it: `$1.42`, three decimals below one cent (`$0.002`).
pub fn money(usd: f64) -> String {
    if usd > 0.0 && usd < 0.01 {
        format!("${usd:.3}")
    } else {
        format!("${usd:.2}")
    }
}

/// Durations as the design writes them: `18 min`, `~34 min`, `2 h 05 min`.
pub fn duration(ms: i64) -> String {
    let minutes = (ms.max(0) + 30_000) / 60_000;
    if minutes < 60 {
        format!("{minutes} min")
    } else {
        format!("{} h {:02} min", minutes / 60, minutes % 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_like_the_design() {
        assert_eq!(money(1.42), "$1.42");
        assert_eq!(money(0.002), "$0.002");
        assert_eq!(money(0.0), "$0.00");
        assert_eq!(duration(34 * 60_000), "34 min");
        assert_eq!(duration(125 * 60_000), "2 h 05 min");
    }
}
