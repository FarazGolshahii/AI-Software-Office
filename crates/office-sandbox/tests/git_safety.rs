//! P1.6 git safety: the integration worktree, exact snapshot / undo, task branches that land
//! after QA, and "`main` never moves" (ADR-0010).

use office_sandbox::git::{self, OfficeRepo};

fn repo() -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let ws = dir.path().join("task-saas");
    std::fs::create_dir_all(ws.join("src")).unwrap();
    std::fs::write(ws.join("README.md"), "# Task SaaS\n").unwrap();
    std::fs::write(ws.join("src/a.txt"), "alpha\n").unwrap();
    git::init(&ws).unwrap();
    (dir, ws)
}

#[test]
fn inspect_reports_repo_state() {
    let dir = tempfile::tempdir().unwrap();
    assert!(!git::inspect(dir.path()).is_repo);
    let (_dir, ws) = repo();
    let info = git::inspect(&ws);
    assert!(info.is_repo && info.has_commits);
    assert!(info.branch.is_some());
}

#[test]
fn worktree_snapshot_undo_and_branches() {
    let (_dir, ws) = repo();
    let main_branch = git::inspect(&ws).branch.unwrap();
    let main_before = git::inspect(&ws).head.unwrap();

    let office = OfficeRepo::open_or_create(&ws, "task-saas-mvp").unwrap();
    let wt = office.worktree().to_path_buf();
    assert!(wt.starts_with(ws.join(".virtual-office")));
    // The checkout follows the repository's line-ending settings (core.autocrlf on Windows).
    let checked_out = std::fs::read_to_string(wt.join("README.md")).unwrap();
    assert_eq!(checked_out.replace("\r\n", "\n"), "# Task SaaS\n");
    let original_a = std::fs::read(wt.join("src/a.txt")).unwrap();
    let exclude = std::fs::read_to_string(ws.join(".git/info/exclude")).unwrap();
    assert!(exclude.contains(".virtual-office/"));

    // Snapshot, then a "turn" edits, adds and deletes files.
    let s0 = office.snapshot().unwrap();
    std::fs::write(wt.join("src/a.txt"), "alpha\r\nbeta\r\n").unwrap();
    std::fs::write(wt.join("src/new.bin"), [0u8, 159, 146, 150, 13, 10]).unwrap();
    std::fs::remove_file(wt.join("README.md")).unwrap();
    let s1 = office.snapshot().unwrap();
    assert_ne!(s0, s1);
    let mut changed = office.changed_between(&s0, &s1).unwrap();
    changed.sort();
    assert_eq!(changed, vec!["README.md", "src/a.txt", "src/new.bin"]);

    // Undo restores the exact bytes.
    let restored = office.restore(&s0).unwrap();
    assert_eq!(restored.len(), 3, "{restored:?}");
    assert_eq!(
        std::fs::read(wt.join("src/a.txt")).unwrap(),
        original_a,
        "byte-exact, line endings included"
    );
    assert_eq!(
        std::fs::read_to_string(wt.join("README.md")).unwrap(),
        checked_out
    );
    assert!(!wt.join("src/new.bin").exists());
    assert_eq!(office.snapshot().unwrap(), s0);

    // Redo by restoring s1: mixed line endings and binary content come back byte for byte.
    office.restore(&s1).unwrap();
    assert_eq!(
        std::fs::read(wt.join("src/a.txt")).unwrap(),
        b"alpha\r\nbeta\r\n"
    );
    assert_eq!(
        std::fs::read(wt.join("src/new.bin")).unwrap(),
        [0u8, 159, 146, 150, 13, 10]
    );
    assert_eq!(
        office.read_at(&s1, "src/a.txt").unwrap().unwrap(),
        b"alpha\r\nbeta\r\n"
    );
    assert_eq!(office.read_at(&s1, "README.md").unwrap(), None);
    office.restore(&s0).unwrap();

    // Task 101 commits its file and lands by fast-forward.
    std::fs::write(wt.join("src/a.txt"), "alpha v2\n").unwrap();
    let c101 = office
        .commit_task(101, &["src/a.txt".to_owned()], "TSK-101: alpha v2")
        .unwrap();
    assert_eq!(
        office.branch_tip("ai-office/task-101").unwrap().as_deref(),
        Some(c101.as_str())
    );
    let landed = office.land_task(101, "QA passed TSK-101").unwrap();
    assert_eq!(landed, c101, "fast-forward");
    assert_eq!(
        office
            .branch_tip("ai-office/task-saas-mvp")
            .unwrap()
            .as_deref(),
        Some(c101.as_str())
    );

    // Two tasks branch from the same tip; the second lands as a merge commit with both changes.
    std::fs::write(wt.join("src/b.txt"), "bravo\n").unwrap();
    office
        .commit_task(102, &["src/b.txt".to_owned()], "TSK-102")
        .unwrap();
    std::fs::write(wt.join("src/c.txt"), "charlie\n").unwrap();
    office
        .commit_task(103, &["src/c.txt".to_owned()], "TSK-103")
        .unwrap();
    office.land_task(102, "QA passed TSK-102").unwrap();
    let merged = office.land_task(103, "QA passed TSK-103").unwrap();
    let tip = office
        .branch_tip("ai-office/task-saas-mvp")
        .unwrap()
        .unwrap();
    assert_eq!(merged, tip);
    // Re-landing is a no-op.
    assert_eq!(office.land_task(103, "again").unwrap(), tip);

    // Nothing the office did moved the user's branch.
    assert_eq!(
        office.branch_tip(&main_branch).unwrap().unwrap(),
        main_before
    );
    assert_eq!(git::inspect(&ws).head.unwrap(), main_before);
    // The user's own checkout never saw the agents' files.
    assert!(!ws.join("src/b.txt").exists());

    // Reopening finds the same worktree and base.
    let again = OfficeRepo::open_or_create(&ws, "task-saas-mvp").unwrap();
    assert_eq!(again.worktree(), office.worktree());
}

/// Every branch move is recorded as the office, whoever runs it: ref updates never depend on the
/// user's git identity, so they also work where git has no `user.name` or `user.email`.
#[test]
fn branch_moves_are_recorded_as_the_office() {
    let (_dir, ws) = repo();
    let office = OfficeRepo::open_or_create(&ws, "task-saas").unwrap();
    std::fs::write(office.worktree().join("src/a.txt"), "alpha v2\n").unwrap();
    office
        .commit_task(7, &["src/a.txt".to_owned()], "TSK-7")
        .unwrap();
    office.land_task(7, "QA passed TSK-7").unwrap();
    let logs = ws.join(".git/logs/refs/heads/ai-office");
    for branch in ["task-saas", "task-7"] {
        let log = std::fs::read_to_string(logs.join(branch)).unwrap();
        assert!(log.lines().count() >= 1, "{branch} has no reflog");
        for line in log.lines() {
            assert!(
                line.contains("AI Office <office@localhost>"),
                "{branch}: {line}"
            );
        }
    }
}

/// The decision log travels with the code: the office commits it on the integration branch
/// itself, on top of what the tasks landed, and only when it changed.
#[test]
fn office_files_commit_on_the_integration_branch() {
    let (_dir, ws) = repo();
    let office = OfficeRepo::open_or_create(&ws, "task-saas").unwrap();
    let wt = office.worktree().to_path_buf();
    std::fs::write(wt.join("src/a.txt"), "alpha v2\n").unwrap();
    office
        .commit_task(7, &["src/a.txt".to_owned()], "TSK-7")
        .unwrap();
    let landed = office.land_task(7, "QA passed TSK-7").unwrap();

    std::fs::create_dir_all(wt.join("docs")).unwrap();
    std::fs::write(wt.join("docs/DECISION_LOG.md"), "# Decision log\n").unwrap();
    let log = ["docs/DECISION_LOG.md".to_owned()];
    let tip = office.commit_integration(&log, "Decision log").unwrap();
    assert_ne!(tip, landed);
    assert_eq!(
        office.branch_tip("ai-office/task-saas").unwrap().as_deref(),
        Some(tip.as_str())
    );
    let (_, changes) = office.integration_changes().unwrap();
    let paths: Vec<&str> = changes.iter().map(|c| c.path.as_str()).collect();
    assert_eq!(paths, ["docs/DECISION_LOG.md", "src/a.txt"]);
    // Unchanged: no empty commit.
    assert_eq!(office.commit_integration(&log, "again").unwrap(), tip);
    // The user's checkout never sees it.
    assert!(!ws.join("docs/DECISION_LOG.md").exists());
}

#[test]
fn restore_paths_leaves_other_agents_files_alone() {
    let (_dir, ws) = repo();
    let office = OfficeRepo::open_or_create(&ws, "paths").unwrap();
    let wt = office.worktree().to_path_buf();
    let original_a = std::fs::read(wt.join("src/a.txt")).unwrap();
    let s0 = office.snapshot().unwrap();
    // Kai's turn edits a.txt and creates k.txt; meanwhile Mia writes m.txt.
    std::fs::write(wt.join("src/a.txt"), "kai was here\n").unwrap();
    std::fs::write(wt.join("src/k.txt"), "kai\n").unwrap();
    std::fs::write(wt.join("src/m.txt"), "mia\n").unwrap();
    let restored = office
        .restore_paths(
            &s0,
            &[
                "src/a.txt".to_owned(),
                "src/k.txt".to_owned(),
                "../escape".to_owned(),
            ],
        )
        .unwrap();
    assert_eq!(restored, vec!["src/a.txt", "src/k.txt"]);
    assert_eq!(std::fs::read(wt.join("src/a.txt")).unwrap(), original_a);
    assert!(!wt.join("src/k.txt").exists());
    assert_eq!(
        std::fs::read_to_string(wt.join("src/m.txt")).unwrap(),
        "mia\n",
        "Mia's file survives"
    );
    // Restoring again changes nothing.
    assert!(
        office
            .restore_paths(&s0, &["src/a.txt".to_owned()])
            .unwrap()
            .is_empty()
    );
}

#[test]
fn not_a_repository_is_reported() {
    let dir = tempfile::tempdir().unwrap();
    let err = OfficeRepo::open_or_create(dir.path(), "x").unwrap_err();
    assert!(err.to_string().contains("not a git repository"), "{err}");
}
