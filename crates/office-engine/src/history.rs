//! The lines of a task's history (`GetTaskHistory`, the Inspector's History tab, plan P2.9): a
//! readable summary for each stored event, and nothing for the events that only drive the floor
//! and the board, which show them already.

use office_protocol::*;
use serde_json::Value;

/// Event kinds a task's history leaves out.
const LEFT_OUT: &[&str] = &[
    "TaskUpdated",
    "BudgetUpdated",
    "LeaseChanged",
    "DocRead",
    "AgentStateChanged",
    "AgentWalkTriggered",
    "AgentUpdated",
    "TurnStarted",
    "TokenStreamChunk",
];

/// The summary and cost of one stored event, or `None` when the history leaves it out.
pub(crate) fn summarize(kind: &str, payload_json: &str) -> Option<(String, Option<f64>)> {
    if LEFT_OUT.contains(&kind) {
        return None;
    }
    let Ok(event) = serde_json::from_str::<ServerEvent>(payload_json) else {
        return Some((sentence(kind), None));
    };
    Some(match event {
        ServerEvent::TaskTransitioned {
            from_status,
            to_status,
            reason,
            ..
        } => (
            format!(
                "{} → {}{}",
                words(from_status.as_str()),
                words(to_status.as_str()),
                reason.map(|r| format!(" ({r})")).unwrap_or_default()
            ),
            None,
        ),
        ServerEvent::ActivityLogged { activity } => (activity.text, None),
        ServerEvent::LedgerEntry { entry } => (
            format!(
                "{} · {} in / {} out",
                entry.model_id, entry.prompt_tokens, entry.completion_tokens
            ),
            Some(entry.cost_usd),
        ),
        ServerEvent::HandoffDelivered { handoff } => (
            format!("{} · {}", handoff.handoff_type, handoff.summary),
            None,
        ),
        ServerEvent::TurnFinished { turn } => {
            let files = match turn.files.len() {
                1 => "1 file".to_owned(),
                n => format!("{n} files"),
            };
            let outcome = turn.outcome.map(|o| words(o.as_str()));
            (
                outcome.map_or(files.clone(), |o| format!("{o} · {files}")),
                Some(turn.cost_usd),
            )
        }
        ServerEvent::ConsultStarted { consult } => (format!("asked: {}", consult.question), None),
        ServerEvent::ConsultAnswered { consult } => (
            match consult.answer {
                Some(answer) => format!("{} → {answer}", consult.question),
                None => consult.question,
            },
            Some(consult.cost_usd),
        ),
        ServerEvent::ApprovalRequested { approval } => (subject(&approval), None),
        ServerEvent::ApprovalResolved { approval } => (
            format!(
                "{} · {}",
                words(approval.status.as_str()),
                subject(&approval)
            ),
            None,
        ),
        ServerEvent::ProgressUpdated {
            progress,
            acceptance_criteria,
            ..
        } => (progress_line(progress.as_ref(), &acceptance_criteria), None),
        ServerEvent::ScrumAlert { alert } => (alert.title, None),
        ServerEvent::AlertResolved { status, .. } => (words(status.as_str()), None),
        ServerEvent::DirectiveRecorded { directive } => (directive.text, None),
        ServerEvent::WikiDocUpdated { doc, .. } => (
            if doc.status_text.is_empty() {
                doc.path
            } else {
                format!("{} · {}", doc.path, doc.status_text)
            },
            None,
        ),
        other => (sentence(other.kind()), None),
    })
}

/// "Step 3 of 4 · error codes", else the acceptance criteria met.
fn progress_line(progress: Option<&TaskProgress>, criteria: &[Criterion]) -> String {
    if let Some(p) = progress.filter(|p| !p.steps.is_empty()) {
        let n = p.steps.len();
        let at = (p.current as usize + 1).min(n);
        let label = p
            .label
            .clone()
            .or_else(|| p.steps.get(at - 1).cloned())
            .unwrap_or_default();
        return if label.is_empty() {
            format!("Step {at} of {n}")
        } else {
            format!("Step {at} of {n} · {label}")
        };
    }
    let met = criteria
        .iter()
        .filter(|c| c.status == CriterionStatus::Done)
        .count();
    format!("{met} of {} criteria met", criteria.len())
}

/// What an approval is about: the command, the question, or its kind.
fn subject(approval: &Approval) -> String {
    for key in ["command", "question", "path", "tool"] {
        if let Some(Value::String(s)) = approval.payload.get(key) {
            return s.clone();
        }
    }
    words(approval.kind.as_str())
}

/// `APPROVED_ONCE` → "Approved once".
fn words(wire: &str) -> String {
    let lower = wire.replace('_', " ").to_lowercase();
    let mut chars = lower.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => lower,
    }
}

/// `ProjectPhaseChanged` → "Project phase changed".
fn sentence(kind: &str) -> String {
    let mut out = String::with_capacity(kind.len() + 4);
    for (i, ch) in kind.chars().enumerate() {
        if i > 0 && ch.is_uppercase() {
            out.push(' ');
            out.extend(ch.to_lowercase());
        } else {
            out.push(ch);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn line(event: &ServerEvent) -> Option<(String, Option<f64>)> {
        summarize(event.kind(), &serde_json::to_string(event).unwrap())
    }

    #[test]
    fn leaves_out_what_only_drives_the_floor() {
        let state = json!({
            "type": "AgentStateChanged", "agent_id": "agt_1", "prev_state": "IDLE",
            "new_state": "CODING", "task_id": null, "frozen_reason": null, "status_bubble": null
        });
        assert_eq!(summarize("AgentStateChanged", &state.to_string()), None);
        assert_eq!(summarize("TurnStarted", "{}"), None);
    }

    #[test]
    fn reads_moves_progress_and_approvals() {
        let moved = ServerEvent::TaskTransitioned {
            task_id: "tsk_1".into(),
            from_status: TaskStatus::Backlog,
            to_status: TaskStatus::Ready,
            assigned_agent_id: None,
            rework_count: 0,
            reason: Some("dependencies done".into()),
        };
        assert_eq!(
            line(&moved),
            Some(("Backlog → Ready (dependencies done)".into(), None))
        );

        let progress = ServerEvent::ProgressUpdated {
            task_id: "tsk_1".into(),
            progress: Some(TaskProgress {
                steps: vec!["Pagination".into(), "Cursors".into(), "Error codes".into()],
                current: 2,
                label: None,
                thought: None,
                updated_at: 0,
            }),
            acceptance_criteria: vec![],
        };
        assert_eq!(
            line(&progress),
            Some(("Step 3 of 3 · Error codes".into(), None))
        );

        let mut approval = samples::server_events()
            .into_iter()
            .find_map(|e| match e {
                ServerEvent::ApprovalRequested { approval } => Some(approval),
                _ => None,
            })
            .expect("a sample approval");
        approval.payload = json!({ "command": "npm install @dnd-kit/core" });
        approval.status = ApprovalStatus::ApprovedOnce;
        assert_eq!(
            line(&ServerEvent::ApprovalResolved { approval }),
            Some(("Approved once · npm install @dnd-kit/core".into(), None))
        );
    }

    #[test]
    fn names_events_it_has_no_words_for() {
        assert_eq!(
            summarize("ProjectPhaseChanged", "not json"),
            Some(("Project phase changed".into(), None))
        );
    }
}
