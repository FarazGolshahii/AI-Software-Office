//! Git safety (security spec §5, ADR-0010, plan P1.6), all in-process with `gix`.
//!
//! - Agents never work in your checkout. They share one **integration worktree** — a linked
//!   `git worktree` on `ai-office/<slug>` at `<workspace>/.virtual-office/worktrees/<slug>` —
//!   so file leases and co-working behave as specified. `.virtual-office/` is added to
//!   `.git/info/exclude`.
//! - Before every turn the engine takes a **snapshot**: the worktree state written as a tree
//!   object (raw bytes, so an undo restores exactly what was on disk). "Undo last turn" restores
//!   the worktree to that tree.
//! - When a task hands off, its files are committed to `ai-office/task-<n>` through gix's to-git
//!   filters (byte-identical to `git add`); when QA passes, the task branch **lands** on the
//!   integration branch (fast-forward when possible, otherwise a merge commit).
//! - Only `refs/heads/ai-office/*` ever move. Your branches, your `HEAD` and your files are
//!   never touched.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use gix::ObjectId;
use gix::bstr::{BStr, ByteSlice};
use gix::filter::plumbing::pipeline::convert::ToGitOutcome;
use gix::object::tree::EntryKind;
use gix::refs::transaction::PreviousValue;

use crate::error::{SandboxError, SandboxResult};

/// Prefix of every branch the office writes.
pub const BRANCH_PREFIX: &str = "ai-office/";
const COMMITTER_NAME: &str = "AI Office";
const COMMITTER_EMAIL: &str = "office@localhost";

fn git_err(e: impl std::fmt::Display) -> SandboxError {
    SandboxError::Git(e.to_string())
}

/// Opens a repository with the office as its committer, an in-memory override that leaves the
/// user's git config untouched. Branch updates then record the office in the reflog, like its
/// commits do, and work where git has no `user.name` or `user.email` (fresh machines, CI).
fn open_repo(path: &Path) -> gix::Result<gix::Repository> {
    gix::open_opts(
        path,
        gix::open::Options::default().config_overrides([
            format!("committer.name={COMMITTER_NAME}"),
            format!("committer.email={COMMITTER_EMAIL}"),
        ]),
    )
}

/// What onboarding needs to know about a folder (plan P2.5 step 2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoInfo {
    pub is_repo: bool,
    pub has_commits: bool,
    /// Short name of the checked-out branch.
    pub branch: Option<String>,
    pub head: Option<String>,
}

/// Inspects `workspace` without changing it.
pub fn inspect(workspace: &Path) -> RepoInfo {
    match open_repo(workspace) {
        Ok(repo) => {
            let head = repo.head_id().ok().map(|id| id.to_string());
            RepoInfo {
                is_repo: true,
                has_commits: head.is_some(),
                branch: repo
                    .head_name()
                    .ok()
                    .flatten()
                    .map(|n| n.shorten().to_string()),
                head,
            }
        }
        Err(_) => RepoInfo {
            is_repo: false,
            has_commits: false,
            branch: None,
            head: None,
        },
    }
}

fn signature_time() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default();
    format!("{secs} +0000")
}

/// "Initialize Git here": a new repository whose first commit holds the folder's files.
pub fn init(workspace: &Path) -> SandboxResult<String> {
    let repo = gix::init(workspace).map_err(git_err)?;
    let mut editor = repo
        .edit_tree(ObjectId::empty_tree(repo.object_hash()))
        .map_err(git_err)?;
    let mut stack = vec![workspace.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir)? {
            let entry = entry?;
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            let ty = entry.file_type()?;
            if ty.is_symlink() {
                continue;
            }
            if ty.is_dir() {
                if ![
                    ".git",
                    ".virtual-office",
                    "node_modules",
                    "target",
                    ".venv",
                    "dist",
                ]
                .contains(&name.as_str())
                {
                    stack.push(path);
                }
                continue;
            }
            let rel = path
                .strip_prefix(workspace)
                .map_err(git_err)?
                .to_string_lossy()
                .replace('\\', "/");
            let blob = repo.write_blob(std::fs::read(&path)?).map_err(git_err)?;
            editor
                .upsert(rel.as_str(), EntryKind::Blob, blob)
                .map_err(git_err)?;
        }
    }
    let tree = editor.write().map_err(git_err)?.detach();
    let time = signature_time();
    let sig = gix::actor::SignatureRef {
        name: BStr::new(COMMITTER_NAME),
        email: BStr::new(COMMITTER_EMAIL),
        time: &time,
    };
    let commit = repo
        .commit_as(
            sig,
            sig,
            "HEAD",
            "Initial commit (AI Office)",
            tree,
            Vec::<ObjectId>::new(),
        )
        .map_err(git_err)?;
    Ok(commit.to_string())
}

/// One file of `OfficeRepo::integration_changes`: `None` on the side where it does not exist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangedFile {
    pub path: String,
    pub old: Option<Vec<u8>>,
    pub new: Option<Vec<u8>>,
}

/// The office's view of one workspace repository.
#[derive(Debug, Clone)]
pub struct OfficeRepo {
    workspace: PathBuf,
    worktree: PathBuf,
    slug: String,
    /// The commit the worktree was checked out at; its tree is what the worktree index holds.
    base_commit: ObjectId,
}

impl OfficeRepo {
    /// Opens the integration worktree for `slug`, creating branch and worktree on first use.
    pub fn open_or_create(workspace: &Path, slug: &str) -> SandboxResult<OfficeRepo> {
        let repo = open_repo(workspace).map_err(|e| {
            SandboxError::Git(format!(
                "{} is not a git repository ({e}); initialise it first",
                workspace.display()
            ))
        })?;
        let head = repo.head_id().map_err(|_| {
            SandboxError::Git(
                "the repository has no commits yet; commit once or initialise it".into(),
            )
        })?;
        let office_dir = workspace.join(".virtual-office");
        std::fs::create_dir_all(office_dir.join("state"))?;
        exclude_office_dir(&repo)?;

        let branch = format!("refs/heads/{BRANCH_PREFIX}{slug}");
        let worktree = office_dir.join("worktrees").join(slug);
        let state_file = office_dir.join("state").join(format!("{slug}.base"));
        if worktree.join(".git").exists() && state_file.exists() {
            let text = std::fs::read_to_string(&state_file)?;
            let base_commit = ObjectId::from_hex(text.trim().as_bytes()).map_err(git_err)?;
            return Ok(OfficeRepo {
                workspace: workspace.to_path_buf(),
                worktree,
                slug: slug.to_owned(),
                base_commit,
            });
        }
        let start = match repo.try_find_reference(branch.as_str()).map_err(git_err)? {
            Some(mut r) => r.peel_to_id().map_err(git_err)?.detach(),
            None => {
                let id = head.detach();
                repo.reference(
                    branch.as_str(),
                    id,
                    PreviousValue::MustNotExist,
                    "ai-office: integration branch",
                )
                .map_err(git_err)?;
                id
            }
        };
        if worktree.exists() {
            // A half-created worktree from an interrupted start: clear it and retry.
            std::fs::remove_dir_all(&worktree)?;
        }
        std::fs::create_dir_all(worktree.parent().unwrap_or(&office_dir))?;
        let full: gix::refs::FullName = branch.as_str().try_into().map_err(git_err)?;
        repo.add_worktree(
            &worktree,
            gix::worktree::add::Head::Attached(full),
            gix::progress::Discard,
            &AtomicBool::new(false),
        )
        .map_err(git_err)?;
        std::fs::write(&state_file, start.to_string())?;
        Ok(OfficeRepo {
            workspace: workspace.to_path_buf(),
            worktree,
            slug: slug.to_owned(),
            base_commit: start,
        })
    }

    /// Where agents work.
    pub fn worktree(&self) -> &Path {
        &self.worktree
    }

    pub fn workspace(&self) -> &Path {
        &self.workspace
    }

    pub fn integration_branch(&self) -> String {
        format!("{BRANCH_PREFIX}{}", self.slug)
    }

    pub fn task_branch(seq: u32) -> String {
        format!("{BRANCH_PREFIX}task-{seq}")
    }

    fn open(&self) -> SandboxResult<gix::Repository> {
        open_repo(&self.worktree).map_err(git_err)
    }

    fn base_tree(&self, repo: &gix::Repository) -> SandboxResult<ObjectId> {
        Ok(repo
            .find_commit(self.base_commit)
            .map_err(git_err)?
            .tree_id()
            .map_err(git_err)?
            .detach())
    }

    /// Writes the current worktree state as a tree and returns its id (pre-turn snapshot).
    /// Ignored files (per `.gitignore`) are not part of it.
    pub fn snapshot(&self) -> SandboxResult<String> {
        let repo = self.open()?;
        let base = self.base_tree(&repo)?;
        let base_tree = repo.find_tree(base).map_err(git_err)?;
        let mut editor = repo.edit_tree(base).map_err(git_err)?;
        for (path, change) in self.changes(&repo)? {
            match change {
                Change::Removed => {
                    editor.remove(path.as_str()).map_err(git_err)?;
                }
                Change::Written => {
                    let file = self.worktree.join(&path);
                    let Ok(meta) = std::fs::symlink_metadata(&file) else {
                        continue;
                    };
                    if !meta.is_file() {
                        continue;
                    }
                    let blob = repo.write_blob(std::fs::read(&file)?).map_err(git_err)?;
                    let kind = match base_tree.lookup_entry_by_path(path.as_str()) {
                        Ok(Some(e)) if e.mode().is_executable() => EntryKind::BlobExecutable,
                        _ => EntryKind::Blob,
                    };
                    editor.upsert(path.as_str(), kind, blob).map_err(git_err)?;
                }
            }
        }
        Ok(editor.write().map_err(git_err)?.detach().to_string())
    }

    /// Paths that differ from the checkout (status), without rename detection.
    fn changes(&self, repo: &gix::Repository) -> SandboxResult<Vec<(String, Change)>> {
        let mut out = Vec::new();
        let iter = repo
            .status(gix::progress::Discard)
            .map_err(git_err)?
            .untracked_files(gix::status::UntrackedFiles::Files)
            .index_worktree_rewrites(None)
            .into_index_worktree_iter(Vec::new())
            .map_err(git_err)?;
        for item in iter {
            let item = item.map_err(git_err)?;
            let path = item.rela_path().to_str_lossy().into_owned();
            if path.starts_with(".virtual-office") {
                continue;
            }
            use gix::status::index_worktree::iter::Summary;
            match item.summary() {
                Some(Summary::Removed) => out.push((path, Change::Removed)),
                Some(
                    Summary::Added | Summary::Modified | Summary::TypeChange | Summary::IntentToAdd,
                ) => out.push((path, Change::Written)),
                _ => {}
            }
        }
        Ok(out)
    }

    /// Every blob path in a tree, with its id.
    fn flatten(
        repo: &gix::Repository,
        tree: ObjectId,
    ) -> SandboxResult<BTreeMap<String, ObjectId>> {
        let mut out = BTreeMap::new();
        let mut stack = vec![(String::new(), tree)];
        while let Some((prefix, id)) = stack.pop() {
            let tree = repo.find_tree(id).map_err(git_err)?;
            for entry in tree.iter() {
                let entry = entry.map_err(git_err)?;
                let name = entry.filename().to_str_lossy();
                let path = if prefix.is_empty() {
                    name.into_owned()
                } else {
                    format!("{prefix}/{name}")
                };
                if entry.mode().is_tree() {
                    stack.push((path, entry.oid().to_owned()));
                } else if entry.mode().is_blob() || entry.mode().is_executable() {
                    out.insert(path, entry.oid().to_owned());
                }
            }
        }
        Ok(out)
    }

    /// Restores the worktree to `snapshot` ("Undo last turn"). Returns the paths it changed.
    pub fn restore(&self, snapshot: &str) -> SandboxResult<Vec<String>> {
        let repo = self.open()?;
        let target = ObjectId::from_hex(snapshot.as_bytes()).map_err(git_err)?;
        let current = ObjectId::from_hex(self.snapshot()?.as_bytes()).map_err(git_err)?;
        if current == target {
            return Ok(Vec::new());
        }
        let want = Self::flatten(&repo, target)?;
        let have = Self::flatten(&repo, current)?;
        // Files the snapshot holds unmodified come from the checkout, which ran git's
        // to-worktree filters (e.g. `core.autocrlf`); write them the same way. Files the turn
        // had modified were stored raw and are written back raw.
        let base = Self::flatten(&repo, self.base_tree(&repo)?)?;
        let (mut pipeline, _index) = repo.filter_pipeline(None).map_err(git_err)?;
        let mut changed = Vec::new();
        for (path, id) in &want {
            if have.get(path) != Some(id) {
                let raw = repo.find_object(*id).map_err(git_err)?.detach().data;
                let data = if base.get(path) == Some(id) {
                    to_worktree(&mut pipeline, raw, path)
                } else {
                    raw
                };
                let file = self.worktree.join(path);
                if let Some(parent) = file.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::write(&file, data)?;
                changed.push(path.clone());
            }
        }
        for path in have.keys() {
            if !want.contains_key(path) {
                let file = self.worktree.join(path);
                if file.exists() {
                    std::fs::remove_file(&file)?;
                }
                changed.push(path.clone());
            }
        }
        changed.sort();
        Ok(changed)
    }

    /// Restores only `paths` to their content in `snapshot`, deleting the ones it does not hold.
    /// "Undo last turn" and crash recovery use this, so other agents' concurrent work in other
    /// files stays untouched. Returns the paths it changed.
    pub fn restore_paths(&self, snapshot: &str, paths: &[String]) -> SandboxResult<Vec<String>> {
        let repo = self.open()?;
        let target = ObjectId::from_hex(snapshot.as_bytes()).map_err(git_err)?;
        let want = Self::flatten(&repo, target)?;
        let base = Self::flatten(&repo, self.base_tree(&repo)?)?;
        let (mut pipeline, _index) = repo.filter_pipeline(None).map_err(git_err)?;
        let mut changed = Vec::new();
        for path in paths {
            // Turn files are already normalised; refuse anything else defensively.
            let Ok(rel) = crate::paths::normalize(path) else {
                continue;
            };
            if rel.is_empty() || rel.starts_with(".git/") || rel.starts_with(".virtual-office") {
                continue;
            }
            let file = self.worktree.join(&rel);
            match want.get(&rel) {
                Some(id) => {
                    let raw = repo.find_object(*id).map_err(git_err)?.detach().data;
                    let data = if base.get(&rel) == Some(id) {
                        to_worktree(&mut pipeline, raw, &rel)
                    } else {
                        raw
                    };
                    if std::fs::read(&file).ok().as_deref() == Some(data.as_slice()) {
                        continue;
                    }
                    if let Some(parent) = file.parent() {
                        std::fs::create_dir_all(parent)?;
                    }
                    std::fs::write(&file, data)?;
                    changed.push(rel);
                }
                None => {
                    if std::fs::symlink_metadata(&file).is_ok_and(|m| m.is_file()) {
                        std::fs::remove_file(&file)?;
                        changed.push(rel);
                    }
                }
            }
        }
        changed.sort();
        changed.dedup();
        Ok(changed)
    }

    /// Bytes of `path` in a snapshot tree, or `None` if absent.
    pub fn read_at(&self, snapshot: &str, path: &str) -> SandboxResult<Option<Vec<u8>>> {
        let repo = self.open()?;
        let tree_id = ObjectId::from_hex(snapshot.as_bytes()).map_err(git_err)?;
        let tree = repo.find_tree(tree_id).map_err(git_err)?;
        match tree.lookup_entry_by_path(path).map_err(git_err)? {
            Some(entry) => Ok(Some(entry.object().map_err(git_err)?.detach().data)),
            None => Ok(None),
        }
    }

    /// Paths whose content differs between two snapshots.
    pub fn changed_between(&self, a: &str, b: &str) -> SandboxResult<Vec<String>> {
        let repo = self.open()?;
        let a = Self::flatten(&repo, ObjectId::from_hex(a.as_bytes()).map_err(git_err)?)?;
        let b = Self::flatten(&repo, ObjectId::from_hex(b.as_bytes()).map_err(git_err)?)?;
        let mut out: Vec<String> = a
            .iter()
            .filter(|(p, id)| b.get(*p) != Some(*id))
            .map(|(p, _)| p.clone())
            .chain(b.keys().filter(|p| !a.contains_key(*p)).cloned())
            .collect();
        out.sort();
        out.dedup();
        Ok(out)
    }

    fn tip(repo: &gix::Repository, branch: &str) -> SandboxResult<Option<ObjectId>> {
        match repo
            .try_find_reference(format!("refs/heads/{branch}").as_str())
            .map_err(git_err)?
        {
            Some(mut r) => Ok(Some(r.peel_to_id().map_err(git_err)?.detach())),
            None => Ok(None),
        }
    }

    /// Commits the task's files (worktree content, through the to-git filters) on
    /// `ai-office/task-<seq>`. Returns the branch tip; no commit when nothing changed.
    pub fn commit_task(&self, seq: u32, files: &[String], message: &str) -> SandboxResult<String> {
        let repo = self.open()?;
        let integration = Self::tip(&repo, &self.integration_branch())?
            .ok_or_else(|| SandboxError::Git("the integration branch is missing".into()))?;
        let branch = Self::task_branch(seq);
        let parent = Self::tip(&repo, &branch)?.unwrap_or(integration);
        if let Some(commit) = self.commit_files(&repo, &branch, parent, files, message)? {
            return Ok(commit.to_string());
        }
        if Self::tip(&repo, &branch)?.is_none() {
            repo.reference(
                format!("refs/heads/{branch}").as_str(),
                parent,
                PreviousValue::MustNotExist,
                "ai-office: task branch",
            )
            .map_err(git_err)?;
        }
        Ok(parent.to_string())
    }

    /// Commits worktree files straight on the integration branch: what the office keeps itself
    /// rather than a task (the decision log at delivery). Returns the branch tip.
    pub fn commit_integration(&self, files: &[String], message: &str) -> SandboxResult<String> {
        let repo = self.open()?;
        let branch = self.integration_branch();
        let parent = Self::tip(&repo, &branch)?
            .ok_or_else(|| SandboxError::Git("the integration branch is missing".into()))?;
        Ok(self
            .commit_files(&repo, &branch, parent, files, message)?
            .unwrap_or(parent)
            .to_string())
    }

    /// One commit on `branch` over `parent` with `files` as the worktree holds them (a missing
    /// file is removed). `None` when the tree would not change.
    fn commit_files(
        &self,
        repo: &gix::Repository,
        branch: &str,
        parent: ObjectId,
        files: &[String],
        message: &str,
    ) -> SandboxResult<Option<ObjectId>> {
        let parent_tree = Self::tree_of(repo, parent)?;
        let parent_tree_obj = repo.find_tree(parent_tree).map_err(git_err)?;
        let (mut pipeline, index) = repo.filter_pipeline(None).map_err(git_err)?;
        let mut editor = repo.edit_tree(parent_tree).map_err(git_err)?;
        for rel in files {
            let file = self.worktree.join(rel);
            match std::fs::symlink_metadata(&file) {
                Ok(meta) if meta.is_file() => {
                    let reader = std::fs::File::open(&file)?;
                    let mut data = Vec::new();
                    match pipeline
                        .convert_to_git(reader, Path::new(rel), &index)
                        .map_err(git_err)?
                    {
                        ToGitOutcome::Unchanged(mut r) => {
                            r.read_to_end(&mut data)?;
                        }
                        ToGitOutcome::Process(mut r) => {
                            r.read_to_end(&mut data)?;
                        }
                        ToGitOutcome::Buffer(bytes) => data.extend_from_slice(bytes),
                    }
                    let blob = repo.write_blob(data).map_err(git_err)?;
                    let kind = match parent_tree_obj.lookup_entry_by_path(rel.as_str()) {
                        Ok(Some(e)) if e.mode().is_executable() => EntryKind::BlobExecutable,
                        _ => EntryKind::Blob,
                    };
                    editor.upsert(rel.as_str(), kind, blob).map_err(git_err)?;
                }
                Ok(_) => {}
                Err(_) => {
                    editor.remove(rel.as_str()).map_err(git_err)?;
                }
            }
        }
        let tree = editor.write().map_err(git_err)?.detach();
        if tree == parent_tree {
            return Ok(None);
        }
        let time = signature_time();
        let sig = gix::actor::SignatureRef {
            name: BStr::new(COMMITTER_NAME),
            email: BStr::new(COMMITTER_EMAIL),
            time: &time,
        };
        let commit = repo
            .commit_as(
                sig,
                sig,
                format!("refs/heads/{branch}").as_str(),
                message,
                tree,
                [parent],
            )
            .map_err(git_err)?;
        Ok(Some(commit.detach()))
    }

    /// Lands `ai-office/task-<seq>` on the integration branch after QA (fast-forward when the
    /// task branch sits on top of it, otherwise a merge commit carrying the task's files).
    pub fn land_task(&self, seq: u32, message: &str) -> SandboxResult<String> {
        let repo = self.open()?;
        let integration_name = format!("refs/heads/{}", self.integration_branch());
        let integration = Self::tip(&repo, &self.integration_branch())?
            .ok_or_else(|| SandboxError::Git("the integration branch is missing".into()))?;
        let Some(task_tip) = Self::tip(&repo, &Self::task_branch(seq))? else {
            return Ok(integration.to_string());
        };
        if task_tip == integration || Self::is_ancestor(&repo, task_tip, integration)? {
            return Ok(integration.to_string());
        }
        if Self::is_ancestor(&repo, integration, task_tip)? {
            repo.reference(
                integration_name.as_str(),
                task_tip,
                PreviousValue::MustExistAndMatch(gix::refs::Target::Object(integration)),
                message,
            )
            .map_err(git_err)?;
            return Ok(task_tip.to_string());
        }
        // Diverged: apply the task's own changes on top of the integration tree.
        let fork_point = Self::merge_base_first_parent(&repo, task_tip, integration)?;
        let task_tree = Self::tree_of(&repo, task_tip)?;
        let fork_tree = Self::tree_of(&repo, fork_point)?;
        let integration_tree = Self::tree_of(&repo, integration)?;
        let task_files = Self::flatten(&repo, task_tree)?;
        let fork_files = Self::flatten(&repo, fork_tree)?;
        let mut editor = repo.edit_tree(integration_tree).map_err(git_err)?;
        for (path, id) in &task_files {
            if fork_files.get(path) != Some(id) {
                editor
                    .upsert(path.as_str(), EntryKind::Blob, *id)
                    .map_err(git_err)?;
            }
        }
        for path in fork_files.keys() {
            if !task_files.contains_key(path) {
                editor.remove(path.as_str()).map_err(git_err)?;
            }
        }
        let tree = editor.write().map_err(git_err)?.detach();
        let time = signature_time();
        let sig = gix::actor::SignatureRef {
            name: BStr::new(COMMITTER_NAME),
            email: BStr::new(COMMITTER_EMAIL),
            time: &time,
        };
        let commit = repo
            .commit_as(
                sig,
                sig,
                integration_name.as_str(),
                message,
                tree,
                [integration, task_tip],
            )
            .map_err(git_err)?;
        Ok(commit.to_string())
    }

    fn tree_of(repo: &gix::Repository, commit: ObjectId) -> SandboxResult<ObjectId> {
        Ok(repo
            .find_commit(commit)
            .map_err(git_err)?
            .tree_id()
            .map_err(git_err)?
            .detach())
    }

    /// Is `ancestor` reachable from `tip` (bounded walk over all parents)?
    fn is_ancestor(
        repo: &gix::Repository,
        ancestor: ObjectId,
        tip: ObjectId,
    ) -> SandboxResult<bool> {
        let mut stack = vec![tip];
        let mut seen = std::collections::HashSet::new();
        while let Some(id) = stack.pop() {
            if id == ancestor {
                return Ok(true);
            }
            if !seen.insert(id) || seen.len() > 10_000 {
                continue;
            }
            let commit = repo.find_commit(id).map_err(git_err)?;
            stack.extend(commit.parent_ids().map(|p| p.detach()));
        }
        Ok(false)
    }

    /// The newest commit on `a`'s history that `b` also reaches.
    fn merge_base_first_parent(
        repo: &gix::Repository,
        a: ObjectId,
        b: ObjectId,
    ) -> SandboxResult<ObjectId> {
        let mut current = Some(a);
        while let Some(id) = current {
            if Self::is_ancestor(repo, id, b)? {
                return Ok(id);
            }
            current = repo
                .find_commit(id)
                .map_err(git_err)?
                .parent_ids()
                .next()
                .map(|p| p.detach());
        }
        Ok(b)
    }

    /// Tree id of the integration branch tip (the base `git_diff` compares against).
    pub fn integration_tree(&self) -> SandboxResult<String> {
        let repo = self.open()?;
        let tip = Self::tip(&repo, &self.integration_branch())?
            .ok_or_else(|| SandboxError::Git("the integration branch is missing".into()))?;
        Ok(Self::tree_of(&repo, tip)?.to_string())
    }

    /// Files that differ between the commit the project started from and the integration
    /// branch tip, with both sides' bytes (Delivered "Review the diff"). Returns the base commit.
    pub fn integration_changes(&self) -> SandboxResult<(String, Vec<ChangedFile>)> {
        let repo = self.open()?;
        let base = Self::flatten(&repo, self.base_tree(&repo)?)?;
        let tip = Self::tip(&repo, &self.integration_branch())?
            .ok_or_else(|| SandboxError::Git("the integration branch is missing".into()))?;
        let head = Self::flatten(&repo, Self::tree_of(&repo, tip)?)?;
        let mut paths: Vec<&String> = base
            .iter()
            .filter(|(p, id)| head.get(*p) != Some(*id))
            .map(|(p, _)| p)
            .chain(head.keys().filter(|p| !base.contains_key(*p)))
            .collect();
        paths.sort();
        paths.dedup();
        let read = |id: &ObjectId| repo.find_object(*id).ok().map(|o| o.detach().data);
        let files = paths
            .into_iter()
            .map(|p| ChangedFile {
                path: p.clone(),
                old: base.get(p).and_then(read),
                new: head.get(p).and_then(read),
            })
            .collect();
        Ok((self.base_commit.to_string(), files))
    }

    /// Tip of a branch in the user's repository (tests: "`main` never moves").
    pub fn branch_tip(&self, branch: &str) -> SandboxResult<Option<String>> {
        let repo = open_repo(&self.workspace).map_err(git_err)?;
        Ok(Self::tip(&repo, branch)?.map(|id| id.to_string()))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Change {
    Written,
    Removed,
}

/// Blob bytes as a checkout would write them (`core.autocrlf`, `.gitattributes`).
fn to_worktree(pipeline: &mut gix::filter::Pipeline<'_>, data: Vec<u8>, path: &str) -> Vec<u8> {
    use gix::filter::plumbing::driver::apply::{Delay, MaybeDelayed};
    use gix::filter::plumbing::pipeline::convert::ToWorktreeOutcome;
    use gix::filter::plumbing::pipeline::convert::to_worktree::{Options, UnknownEncoding};
    let options = Options {
        can_delay: Delay::Forbid,
        unknown_encoding: UnknownEncoding::Ignore,
    };
    match pipeline.convert_to_worktree(&data, path.as_bytes().as_bstr(), options) {
        Ok(ToWorktreeOutcome::Unchanged(bytes)) => bytes.to_vec(),
        Ok(ToWorktreeOutcome::Buffer(bytes)) => bytes.to_vec(),
        Ok(ToWorktreeOutcome::Process(MaybeDelayed::Immediate(mut reader))) => {
            let mut out = Vec::new();
            match reader.read_to_end(&mut out) {
                Ok(_) => out,
                Err(_) => data,
            }
        }
        _ => data,
    }
}

/// Adds `.virtual-office/` to `.git/info/exclude` once.
fn exclude_office_dir(repo: &gix::Repository) -> SandboxResult<()> {
    let info = repo.common_dir().join("info");
    std::fs::create_dir_all(&info)?;
    let exclude = info.join("exclude");
    let current = std::fs::read_to_string(&exclude).unwrap_or_default();
    if !current.lines().any(|l| l.trim() == ".virtual-office/") {
        let mut text = current;
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str("# AI Office: code index and integration worktree (never committed)\n.virtual-office/\n");
        std::fs::write(&exclude, text)?;
    }
    Ok(())
}
