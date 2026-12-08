//! Sam's status briefing (Standup dialog, plan P2.13), built from the event-free state:
//! money, finished and active work, blockers, and up to three recommended next steps taken
//! from the open alerts. Rules only, no model call (the model polish is P4.2).

use office_protocol::*;

use crate::{money, projection};

/// Builds the briefing.
#[allow(clippy::too_many_arguments)]
pub fn briefing(
    project: &Project,
    settings: &ProjectSettings,
    agents: &[Agent],
    tasks: &[Task],
    ledger: &[LedgerEntry],
    alerts: &[Alert],
    now: i64,
) -> Briefing {
    let name_of = |id: &Option<String>| {
        id.as_deref()
            .and_then(|id| agents.iter().find(|a| a.id == id))
            .map(|a| a.name.clone())
    };
    let work: Vec<&Task> = tasks.iter().filter(|t| t.kind == TaskKind::Work).collect();
    let mut done: Vec<&&Task> = work
        .iter()
        .filter(|t| t.status == TaskStatus::Done)
        .collect();
    done.sort_by_key(|t| std::cmp::Reverse(t.completed_at.unwrap_or(0)));
    let completed: Vec<String> = done
        .iter()
        .take(8)
        .map(|t| format!("{} {}", t.key, t.title))
        .collect();
    // Work someone is doing (the Standup artboard lists Kai's and Omar's tasks, not the two
    // waiting in review).
    let in_progress: Vec<String> = work
        .iter()
        .filter(|t| t.status.is_active() && t.status != TaskStatus::InReview)
        .map(|t| match name_of(&t.assigned_agent_id) {
            Some(n) => format!("{} {} · {n}", t.key, t.title),
            None => format!("{} {}", t.key, t.title),
        })
        .collect();
    let mut blockers: Vec<String> = work
        .iter()
        .filter(|t| t.status == TaskStatus::Blocked)
        .map(|t| {
            format!(
                "{} is blocked after {} rework rounds.",
                t.key, t.rework_count
            )
        })
        .collect();
    blockers.extend(
        tasks
            .iter()
            .filter(|t| t.kind == TaskKind::Gate && t.status == TaskStatus::PausedHitl)
            .map(|t| format!("{} waits for your approval.", t.title)),
    );

    let burn = projection::burn_per_hour(ledger, now);
    let proj = projection::projection(
        ledger,
        tasks,
        project.spent_usd,
        project.budget_limit_usd,
        settings.warn_fraction,
        now,
    );
    let mut by_agent: Vec<(String, f64)> = Vec::new();
    for e in ledger {
        match by_agent.iter_mut().find(|(id, _)| *id == e.agent_id) {
            Some(slot) => slot.1 += e.cost_usd,
            None => by_agent.push((e.agent_id.clone(), e.cost_usd)),
        }
    }
    by_agent.sort_by(|a, b| b.1.total_cmp(&a.1));
    let top = by_agent.first().map(|(id, _)| id.clone());

    // Recommendations: the most severe open alerts' first actions.
    let mut sorted: Vec<&Alert> = alerts
        .iter()
        .filter(|a| a.status == AlertStatus::Open)
        .collect();
    sorted.sort_by_key(|a| match a.severity {
        AlertSeverity::Critical => 0,
        AlertSeverity::NeedsYou => 1,
        AlertSeverity::Security => 2,
        AlertSeverity::Warning => 3,
        AlertSeverity::Info => 4,
    });
    let recommendations: Vec<BriefingRecommendation> = sorted
        .iter()
        .filter(|a| !a.actions.is_empty())
        .take(3)
        .map(|a| BriefingRecommendation {
            text: a.title.clone(),
            action: a.actions.first().cloned(),
        })
        .collect();

    let total = work.len();
    let inside = proj.finish_high_usd <= project.budget_limit_usd;
    let summary = format!(
        "{} of {} tasks done, {} spent of {}. Burning {}/h; projected {}–{} to finish, {} the cap.{}",
        done.len(),
        total,
        money(project.spent_usd),
        money(project.budget_limit_usd),
        money(burn),
        money(proj.finish_low_usd),
        money(proj.finish_high_usd),
        if inside { "inside" } else { "over" },
        match blockers.len() {
            0 => String::new(),
            1 => " One item needs you.".to_owned(),
            n => format!(" {n} items need you."),
        }
    );
    Briefing {
        project_id: project.id.clone(),
        created_at: now,
        spent_usd: project.spent_usd,
        limit_usd: project.budget_limit_usd,
        burn_per_hour_usd: burn,
        top_spender_agent_id: top,
        projection: Some(proj),
        completed,
        in_progress,
        blockers,
        recommendations,
        summary,
        model_id: "rules".into(),
        cost_usd: 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use office_protocol::samples;

    #[test]
    fn briefing_lists_work_money_and_actions() {
        let project = samples::project();
        let settings = samples::settings();
        let agents = vec![samples::agent()];
        let mut done = samples::task();
        done.id = "d".into();
        done.status = TaskStatus::Done;
        done.completed_at = Some(1);
        let mut review = samples::task();
        review.id = "r".into();
        review.status = TaskStatus::InReview;
        let tasks = vec![done, samples::task(), review];
        let b = briefing(
            &project,
            &settings,
            &agents,
            &tasks,
            &[samples::ledger_entry()],
            &[samples::alert()],
            0,
        );
        assert_eq!(b.completed.len(), 1);
        assert_eq!(b.in_progress.len(), 1, "work in review is not in progress");
        assert!(b.in_progress[0].ends_with("· Kai"));
        assert_eq!(b.recommendations.len(), 1);
        assert_eq!(b.model_id, "rules");
        assert!(
            b.summary
                .starts_with("1 of 3 tasks done, $1.42 spent of $5.00."),
            "{}",
            b.summary
        );
    }
}
