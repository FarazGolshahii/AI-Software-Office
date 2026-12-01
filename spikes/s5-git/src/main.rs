//! S5: git plumbing for the integration worktree (ADR-0010), `gix` in-process vs the `git` CLI.
//!
//! Builds a synthetic repository of 2,000 files / 50,000 lines in `<scratch>/repo`, adds a
//! linked worktree, then times the operations the engine runs around every agent turn:
//! snapshot, commit + update-ref, diff, and restoring paths from a snapshot.
//!
//! Usage: `s5-git <scratch dir>` (the directory is wiped first).

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use gix::bstr::{BStr, ByteSlice};
use gix::diff::blob::unified_diff::{ConsumeBinaryHunk, ContextSize};
use gix::diff::blob::{Algorithm, InternedInput, UnifiedDiff, diff_with_slider_heuristics};
use gix::filter::plumbing::pipeline::convert::ToGitOutcome;
use gix::object::tree::EntryKind;
use gix::refs::transaction::PreviousValue;

const DIRS: usize = 50;
const FILES_PER_DIR: usize = 40; // 2,000 files
const LINES: usize = 25; // 50,000 lines
const RUNS: usize = 30;
const TOUCHED: usize = 5; // files an agent turn changes

fn main() -> Result<()> {
    let scratch = PathBuf::from(
        std::env::args()
            .nth(1)
            .context("usage: s5-git <scratch dir>")?,
    );
    let scratch = std::path::absolute(scratch)?;
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch)?;
    let repo_dir = scratch.join("repo");
    let wt = scratch.join("wt");

    let paths = create_repo(&repo_dir)?;
    println!(
        "synthetic repo: {} files, {} lines; git {}",
        paths.len(),
        paths.len() * LINES,
        git(&repo_dir, &["--version"])?
    );

    // Worktree add: CLI only (gix cannot create linked worktrees yet).
    let t = Instant::now();
    git(
        &repo_dir,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "ai-office/spike",
            wt.to_str().unwrap(),
            "HEAD",
        ],
    )?;
    println!(
        "git worktree add (checks out 2,000 files): {:.0} ms",
        ms(t.elapsed())
    );

    // The same with gix (Repository::add_worktree, gix 0.91+), on a second branch.
    let main_repo = gix::open(&repo_dir)?;
    let head = main_repo.head_id()?.detach();
    let branch = "refs/heads/ai-office/spike-gix";
    main_repo.reference(branch, head, PreviousValue::MustNotExist, "spike branch")?;
    let t = Instant::now();
    let (_, outcome) = main_repo.add_worktree(
        scratch.join("wt-gix"),
        gix::worktree::add::Head::Attached(gix::refs::FullName::try_from(branch)?),
        gix::progress::Discard,
        &AtomicBool::new(false),
    )?;
    let sample = std::fs::read(scratch.join("wt-gix/src/mod00/file01.rs"))?;
    println!(
        "gix add_worktree (same 2,000 files): {:.0} ms, {} files, CRLF in checkout: {}",
        ms(t.elapsed()),
        outcome.files_updated,
        sample.contains(&13u8)
    );

    let repo = gix::open(&wt)?;
    let base_commit = repo.head_id()?.detach();
    let base_tree = repo.head_tree_id()?.detach();

    // Spawn cost alone.
    report(
        "git --version (process spawn only)",
        (0..RUNS).map(|_| time(|| git(&wt, &["--version"]).map(drop))),
    )?;

    // Snapshot of known paths: blobs + tree edit from the previous snapshot (gix).
    let mut prev_tree = base_tree;
    let mut snapshot_trees = vec![base_tree];
    let mut samples = Vec::new();
    let (mut reads, mut blobs, mut trees) = (Vec::new(), Vec::new(), Vec::new());
    for run in 0..RUNS {
        let touched = touch(&wt, &paths, run)?;
        let t = Instant::now();
        let contents: Vec<Vec<u8>> = touched
            .iter()
            .map(|rel| std::fs::read(wt.join(rel)))
            .collect::<std::io::Result<_>>()?;
        reads.push(t.elapsed());
        let t_blobs = Instant::now();
        let mut editor = repo.edit_tree(prev_tree)?;
        for (rel, data) in touched.iter().zip(contents) {
            let blob = repo.write_blob(data)?;
            editor.upsert(rel.as_str(), EntryKind::Blob, blob)?;
        }
        blobs.push(t_blobs.elapsed());
        let t_tree = Instant::now();
        prev_tree = editor.write()?.detach();
        trees.push(t_tree.elapsed());
        samples.push(t.elapsed());
        snapshot_trees.push(prev_tree);
    }
    report(
        "snapshot, known paths (gix: blobs + tree edit)",
        samples.into_iter().map(Ok),
    )?;
    report("  of which: read 5 files", reads.into_iter().map(Ok))?;
    report(
        "  of which: write 5 blobs (+ editor setup)",
        blobs.into_iter().map(Ok),
    )?;
    report(
        "  of which: write the changed trees",
        trees.into_iter().map(Ok),
    )?;

    // Same worktree state through the CLI with a temporary index: the tree ids must match.
    let index = scratch.join("snapshot.index");
    let cli_tree = snapshot_cli(&wt, &index)?;
    let gix_tree = prev_tree.to_string();
    println!(
        "  CLI write-tree for the same state matches gix: {}",
        cli_tree == gix_tree
    );
    if cli_tree != gix_tree {
        let names = git(&wt, &["diff", "--name-status", &gix_tree, &cli_tree])?;
        let first: Vec<&str> = names.lines().take(4).collect();
        println!(
            "  differing paths ({}): {}",
            names.lines().count(),
            first.join(" | ")
        );
    }

    // The same tree through gix's to-git filter pipeline (core.autocrlf, .gitattributes).
    let (mut pipeline, filter_index) = repo.filter_pipeline(None)?;
    let mut touched_all: Vec<String> = (0..RUNS).flat_map(|r| touched_paths(&paths, r)).collect();
    touched_all.sort();
    touched_all.dedup();
    let mut editor = repo.edit_tree(base_tree)?;
    for rel in &touched_all {
        let blob = repo.write_blob(to_git(&mut pipeline, &filter_index, &wt, rel)?)?;
        editor.upsert(rel.as_str(), EntryKind::Blob, blob)?;
    }
    let filtered_tree = editor.write()?.detach().to_string();
    println!(
        "  with the to-git filter pipeline, gix matches the CLI: {}",
        filtered_tree == cli_tree
    );
    let mut samples = Vec::new();
    for run in 0..RUNS {
        let touched = touched_paths(&paths, run);
        let t = Instant::now();
        for rel in &touched {
            to_git(&mut pipeline, &filter_index, &wt, rel)?;
        }
        samples.push(t.elapsed());
    }
    report(
        "  to-git filter for 5 files (read + convert)",
        samples.into_iter().map(Ok),
    )?;

    // Known-path snapshot with objects kept in memory: how much of it is disk writes.
    let memory_repo = repo.clone().with_object_memory();
    let mut memory_tree = prev_tree;
    let mut samples = Vec::new();
    for run in 0..RUNS {
        let touched = touch(&wt, &paths, 3 * RUNS + run)?;
        let t = Instant::now();
        let mut editor = memory_repo.edit_tree(memory_tree)?;
        for rel in &touched {
            let blob = memory_repo.write_blob(std::fs::read(wt.join(rel))?)?;
            editor.upsert(rel.as_str(), EntryKind::Blob, blob)?;
        }
        memory_tree = editor.write()?.detach();
        samples.push(t.elapsed());
    }
    report(
        "snapshot, known paths, objects in memory (gix)",
        samples.into_iter().map(Ok),
    )?;

    // Snapshot by scanning (after a shell command, paths are unknown): CLI add -A + write-tree.
    let mut samples = Vec::new();
    for run in 0..RUNS {
        touch(&wt, &paths, RUNS + run)?;
        samples.push(time(|| snapshot_cli(&wt, &index).map(drop))?);
    }
    report(
        "snapshot, full scan (CLI: add -A + write-tree, temp index)",
        samples.into_iter().map(Ok),
    )?;

    // Snapshot by scanning with gix status: worktree vs the worktree's own index. The index
    // is brought up to date (untimed, by the CLI) before each scan, so every scan sees exactly
    // one turn's changes. Writing the index back is not included in the gix number.
    git(&wt, &["add", "-A"])?;
    let mut samples = Vec::new();
    for run in 0..RUNS {
        touch(&wt, &paths, 2 * RUNS + run)?;
        let t = Instant::now();
        let changed = scan_gix(&repo)?;
        let mut editor = repo.edit_tree(prev_tree)?;
        for rel in &changed {
            let blob = repo.write_blob(std::fs::read(wt.join(rel))?)?;
            editor.upsert(rel.as_str(), EntryKind::Blob, blob)?;
        }
        prev_tree = editor.write()?.detach();
        samples.push(t.elapsed());
        if run == 0 {
            println!(
                "  gix status found {} changed paths (expected {TOUCHED})",
                changed.len()
            );
        }
        git(&wt, &["add", "-A"])?;
    }
    report(
        "snapshot, full scan (gix status + blobs + tree edit)",
        samples.into_iter().map(Ok),
    )?;

    // Commit + update-ref on a task branch.
    let committer = gix::actor::SignatureRef {
        name: BStr::new("AI Office"),
        email: BStr::new("office@localhost"),
        time: "1764500000 +0000",
    };
    let mut parent = base_commit;
    let mut samples = Vec::new();
    for tree in snapshot_trees.iter().skip(1) {
        let t = Instant::now();
        parent = repo
            .commit_as(
                committer,
                committer,
                "refs/heads/ai-office/task-1",
                "turn",
                *tree,
                [parent],
            )?
            .detach();
        samples.push(t.elapsed());
    }
    report(
        "commit + update-ref (gix commit_as)",
        samples.into_iter().map(Ok),
    )?;

    let mut parent = base_commit.to_string();
    let mut samples = Vec::new();
    for tree in snapshot_trees.iter().skip(1) {
        let tree = tree.to_string();
        let t = Instant::now();
        let commit = git(&wt, &["commit-tree", &tree, "-p", &parent, "-m", "turn"])?;
        git(&wt, &["update-ref", "refs/heads/ai-office/task-2", &commit])?;
        samples.push(t.elapsed());
        parent = commit;
    }
    report(
        "commit + update-ref (CLI: commit-tree + update-ref)",
        samples.into_iter().map(Ok),
    )?;

    // Unified diff between consecutive snapshots (5 files changed each).
    let pairs: Vec<_> = snapshot_trees.windows(2).map(|w| (w[0], w[1])).collect();
    let mut samples = Vec::new();
    let mut lines = 0;
    for (a, b) in &pairs {
        let t = Instant::now();
        lines = diff_gix(&repo, *a, *b)?;
        samples.push(t.elapsed());
    }
    report(
        "unified diff of a turn (gix tree diff + imara)",
        samples.into_iter().map(Ok),
    )?;
    println!("  last gix diff: {lines} lines");
    let mut samples = Vec::new();
    for (a, b) in &pairs {
        let (a, b) = (a.to_string(), b.to_string());
        samples.push(time(|| {
            git(&wt, &["diff", &a, &b]).map(|out| lines = out.lines().count())
        })?);
    }
    report(
        "unified diff of a turn (CLI: git diff)",
        samples.into_iter().map(Ok),
    )?;
    println!("  last CLI diff: {lines} lines");

    // Undo a turn: restore its paths from the snapshot before it.
    let mut samples = Vec::new();
    for (run, tree_id) in snapshot_trees.iter().take(RUNS).enumerate() {
        let touched = touched_paths(&paths, run);
        let t = Instant::now();
        let tree = repo.find_tree(*tree_id)?;
        for rel in &touched {
            let entry = tree
                .lookup_entry_by_path(rel)?
                .context("path missing in snapshot")?;
            let data = entry.object()?.detach().data;
            std::fs::write(wt.join(rel), data)?;
        }
        samples.push(t.elapsed());
    }
    report(
        "restore 5 paths from a snapshot (gix)",
        samples.into_iter().map(Ok),
    )?;
    let mut samples = Vec::new();
    for (run, tree_id) in snapshot_trees.iter().take(RUNS).enumerate() {
        let touched = touched_paths(&paths, run);
        let source = format!("--source={tree_id}");
        let mut args = vec!["restore", source.as_str(), "--worktree", "--"];
        args.extend(touched.iter().map(String::as_str));
        samples.push(time(|| git(&wt, &args).map(drop))?);
    }
    report(
        "restore 5 paths from a snapshot (CLI: git restore)",
        samples.into_iter().map(Ok),
    )?;
    Ok(())
}

/// Writes the synthetic repository and commits it with the CLI. Returns the file paths.
fn create_repo(dir: &Path) -> Result<Vec<String>> {
    let t = Instant::now();
    let mut paths = Vec::new();
    for d in 0..DIRS {
        let sub = dir.join(format!("src/mod{d:02}"));
        std::fs::create_dir_all(&sub)?;
        for f in 0..FILES_PER_DIR {
            let rel = format!("src/mod{d:02}/file{f:02}.rs");
            let body: String = (0..LINES)
                .map(|l| {
                    format!("pub fn f{d}_{f}_{l}(x: u32) -> u32 {{ x.wrapping_mul({l}) + {f} }}\n")
                })
                .collect();
            std::fs::write(dir.join(&rel), body)?;
            paths.push(rel);
        }
    }
    let written = t.elapsed();
    git(dir, &["init", "-q", "-b", "main"])?;
    let t = Instant::now();
    git(dir, &["add", "-A"])?;
    let added = t.elapsed();
    let t = Instant::now();
    git(dir, &["commit", "-q", "-m", "initial"])?;
    println!(
        "setup: write files {:.0} ms, git add -A {:.0} ms, git commit {:.0} ms",
        ms(written),
        ms(added),
        ms(t.elapsed())
    );
    Ok(paths)
}

/// The paths a given turn touches: 5 files spread over the tree.
fn touched_paths(paths: &[String], run: usize) -> Vec<String> {
    (0..TOUCHED)
        .map(|i| paths[(run * 37 + i * 401) % paths.len()].clone())
        .collect()
}

/// Simulates an agent turn: appends a line to 5 files.
fn touch(wt: &Path, paths: &[String], run: usize) -> Result<Vec<String>> {
    let touched = touched_paths(paths, run);
    for rel in &touched {
        let mut body = std::fs::read_to_string(wt.join(rel))?;
        body.push_str(&format!("// turn {run}\n"));
        std::fs::write(wt.join(rel), body)?;
    }
    Ok(touched)
}

/// Worktree bytes → what `git add` would store (autocrlf, eol and filter attributes).
fn to_git(
    pipeline: &mut gix::filter::Pipeline<'_>,
    index: &gix::index::State,
    wt: &Path,
    rel: &str,
) -> Result<Vec<u8>> {
    let file = std::fs::File::open(wt.join(rel))?;
    let mut out = Vec::new();
    match pipeline.convert_to_git(file, Path::new(rel), index)? {
        ToGitOutcome::Unchanged(mut reader) => {
            reader.read_to_end(&mut out)?;
        }
        ToGitOutcome::Process(mut reader) => {
            reader.read_to_end(&mut out)?;
        }
        ToGitOutcome::Buffer(bytes) => out.extend_from_slice(bytes),
    }
    Ok(out)
}

fn snapshot_cli(wt: &Path, index: &Path) -> Result<String> {
    git_env(wt, &["add", "-A"], index)?;
    git_env(wt, &["write-tree"], index)
}

/// Paths whose content differs from the worktree's index, via gix status.
fn scan_gix(repo: &gix::Repository) -> Result<Vec<String>> {
    let mut changed = Vec::new();
    for item in repo
        .status(gix::progress::Discard)?
        .into_index_worktree_iter(Vec::new())?
    {
        let item = item?;
        if item.summary().is_some() {
            changed.push(item.rela_path().to_str_lossy().into_owned());
        }
    }
    Ok(changed)
}

fn diff_gix(repo: &gix::Repository, a: gix::ObjectId, b: gix::ObjectId) -> Result<usize> {
    let (old, new) = (repo.find_tree(a)?, repo.find_tree(b)?);
    let mut lines = 0;
    for change in repo.diff_tree_to_tree(&old, &new, None)? {
        use gix::object::tree::diff::ChangeDetached;
        if let ChangeDetached::Modification {
            previous_id,
            id,
            location,
            entry_mode,
            ..
        } = change
            && entry_mode.is_blob()
        {
            let before = repo.find_blob(previous_id)?.detach().data;
            let after = repo.find_blob(id)?.detach().data;
            let input = InternedInput::new(before.as_slice(), after.as_slice());
            let diff = diff_with_slider_heuristics(Algorithm::Histogram, &input);
            let mut text = format!("--- a/{location}\n+++ b/{location}\n");
            text.push_str(
                &UnifiedDiff::new(
                    &diff,
                    &input,
                    ConsumeBinaryHunk::new(String::new(), "\n"),
                    ContextSize::symmetrical(3),
                )
                .consume()?,
            );
            lines += text.lines().count();
        }
    }
    Ok(lines)
}

fn git(dir: &Path, args: &[&str]) -> Result<String> {
    run_git(Command::new("git").current_dir(dir).args(args))
}

fn git_env(dir: &Path, args: &[&str], index: &Path) -> Result<String> {
    run_git(
        Command::new("git")
            .current_dir(dir)
            .args(args)
            .env("GIT_INDEX_FILE", index),
    )
}

fn run_git(command: &mut Command) -> Result<String> {
    let out = command
        .env("GIT_AUTHOR_NAME", "AI Office")
        .env("GIT_AUTHOR_EMAIL", "office@localhost")
        .env("GIT_COMMITTER_NAME", "AI Office")
        .env("GIT_COMMITTER_EMAIL", "office@localhost")
        .output()?;
    if !out.status.success() {
        bail!("git failed: {}", String::from_utf8_lossy(&out.stderr));
    }
    Ok(String::from_utf8(out.stdout)?.trim().to_owned())
}

fn time(f: impl FnOnce() -> Result<()>) -> Result<Duration> {
    let t = Instant::now();
    f()?;
    Ok(t.elapsed())
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1e3
}

fn report(label: &str, samples: impl Iterator<Item = Result<Duration>>) -> Result<()> {
    let mut v: Vec<f64> = samples.map(|s| s.map(ms)).collect::<Result<_>>()?;
    v.sort_by(f64::total_cmp);
    let p = |q: f64| v[((v.len() - 1) as f64 * q).round() as usize];
    println!(
        "{label:<62} p50 {:>7.2} ms   p95 {:>7.2} ms   (n={})",
        p(0.5),
        p(0.95),
        v.len()
    );
    Ok(())
}
