//! The guarded task state machine (`technical_prd.md` §4.2; ADR-0003, ADR-0013).
//! Illegal transitions raise `ERR_ILLEGAL_TRANSITION`.

use office_protocol::{ErrorInfo, TaskKind, TaskStatus};

use TaskStatus::*;

/// Is `from → to` allowed for a task of `kind`?
pub fn allowed(kind: TaskKind, from: TaskStatus, to: TaskStatus) -> bool {
    if kind == TaskKind::Gate {
        // A gate waits for its dependencies, then for you (ADR-0013).
        return matches!(
            (from, to),
            (Backlog, PausedHitl)
                | (PausedHitl, Done)
                | (PausedHitl, Backlog)
                | (Done, Backlog)
                | (Backlog, Done)
        );
    }
    matches!(
        (from, to),
        (Backlog, Ready)
            | (Ready, Assigned)
            | (Ready, Backlog)
            | (Assigned, Executing)
            | (Assigned, Ready)
            | (Assigned, Backlog)
            | (Assigned, PausedHitl)
            | (Executing, InReview)
            | (Executing, Done)
            | (Executing, PausedHitl)
            | (Executing, Ready)
            | (Executing, Assigned)
            | (PausedHitl, Executing)
            | (PausedHitl, InReview)
            | (PausedHitl, Ready)
            | (PausedHitl, Assigned)
            | (PausedHitl, Done)
            | (PausedHitl, RejectedRework)
            | (InReview, Done)
            | (InReview, RejectedRework)
            | (InReview, InReview)
            | (InReview, PausedHitl)
            | (InReview, Blocked)
            | (InReview, Ready)
            | (RejectedRework, Assigned)
            | (RejectedRework, Executing)
            | (RejectedRework, Blocked)
            | (RejectedRework, Ready)
            | (RejectedRework, PausedHitl)
            | (Blocked, Ready)
            | (Blocked, Assigned)
            | (Blocked, RejectedRework)
            | (Done, RejectedRework)
    )
}

/// Checks a transition and explains a refusal.
pub fn check(kind: TaskKind, key: &str, from: TaskStatus, to: TaskStatus) -> Result<(), ErrorInfo> {
    if from == to && to != InReview {
        return Ok(());
    }
    if allowed(kind, from, to) {
        Ok(())
    } else {
        Err(ErrorInfo::illegal_transition(format!(
            "{key} cannot move from {from} to {to}"
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn happy_path_and_rework_loop() {
        let path = [
            Backlog,
            Ready,
            Assigned,
            Executing,
            InReview,
            RejectedRework,
            Executing,
            InReview,
            Done,
        ];
        for pair in path.windows(2) {
            assert!(allowed(TaskKind::Work, pair[0], pair[1]), "{:?}", pair);
        }
        assert!(allowed(TaskKind::Work, RejectedRework, Blocked));
        assert!(allowed(TaskKind::Work, Blocked, Ready));
    }

    #[test]
    fn refusals() {
        assert!(!allowed(TaskKind::Work, Backlog, Done));
        assert!(!allowed(TaskKind::Work, Done, Ready));
        assert!(!allowed(TaskKind::Work, Ready, Done));
        assert!(!allowed(TaskKind::Gate, Ready, Assigned));
        let err = check(TaskKind::Work, "TSK-1", Done, Executing).unwrap_err();
        assert_eq!(err.code, office_protocol::ErrorCode::ErrIllegalTransition);
        assert!(check(TaskKind::Work, "TSK-1", Ready, Ready).is_ok());
    }

    #[test]
    fn gates_wait_for_you() {
        assert!(allowed(TaskKind::Gate, Backlog, PausedHitl));
        assert!(allowed(TaskKind::Gate, PausedHitl, Done));
        assert!(!allowed(TaskKind::Gate, PausedHitl, Executing));
    }
}
