//! File, AST and diff tools: host policy first, then the WASI guest (security spec §2.1).
//!
//! These are synchronous; the engine calls them from `spawn_blocking`.

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::error::{SandboxError, SandboxResult};
use crate::paths::{Access, PathPolicy};
use crate::wasi::{self, Preopen, ToolHost, ToolKind};

/// Result of `fs_read`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReadResult {
    pub path: String,
    pub content: String,
    pub lines: u64,
    pub bytes: u64,
    pub truncated: bool,
}

/// Result of `fs_write` / `fs_patch`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WriteResult {
    pub path: String,
    pub created: bool,
    pub added: u32,
    pub removed: u32,
    pub bytes: u64,
}

/// One `fs_list` entry (workspace-relative).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub path: String,
    pub kind: String,
    pub size: u64,
}

/// One file in a diff request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FileChange {
    pub path: String,
    pub old: Option<String>,
    pub new: Option<String>,
}

/// A unified diff and per-file counts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DiffResult {
    pub diff: String,
    pub files: Vec<DiffStat>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DiffStat {
    pub path: String,
    pub added: u32,
    pub removed: u32,
    pub action: String,
}

/// The tools of one office, over a loaded [`ToolHost`].
#[derive(Clone)]
pub struct FileTools {
    host: Arc<ToolHost>,
}

fn tool_error(value: &Value) -> Option<SandboxError> {
    if value["ok"].as_bool() == Some(true) {
        return None;
    }
    let kind = value["kind"].as_str().unwrap_or("error").to_owned();
    let message = value["error"].as_str().unwrap_or("tool failed").to_owned();
    Some(if kind == "denied" {
        SandboxError::violation(message)
    } else {
        SandboxError::Tool { kind, message }
    })
}

fn rel_of(guest: &str) -> String {
    guest.trim_start_matches('/').to_owned()
}

impl FileTools {
    pub fn new(host: Arc<ToolHost>) -> Self {
        Self { host }
    }

    pub fn host(&self) -> &Arc<ToolHost> {
        &self.host
    }

    fn preopen(policy: &PathPolicy, writable: bool) -> Preopen {
        Preopen {
            host: policy.root().to_path_buf(),
            guest: "/".to_owned(),
            writable,
        }
    }

    fn call(
        &self,
        kind: ToolKind,
        request: Value,
        policy: &PathPolicy,
        writable: bool,
        fuel: u64,
    ) -> SandboxResult<Value> {
        let output = self.host.call(
            kind,
            &request,
            Some(&Self::preopen(policy, writable)),
            fuel,
            wasi::DEADLINE_TICKS,
        )?;
        match tool_error(&output.value) {
            Some(e) => Err(e),
            None => Ok(output.value),
        }
    }

    /// `fs_read`.
    pub fn read(
        &self,
        policy: &PathPolicy,
        path: &str,
        start_line: Option<u64>,
        max_lines: Option<u64>,
    ) -> SandboxResult<ReadResult> {
        let resolved = policy.resolve(path, Access::Read)?;
        let size = std::fs::metadata(&resolved.host)
            .map(|m| m.len())
            .unwrap_or(0);
        let v = self.call(
            ToolKind::Fs,
            json!({ "op": "read", "path": resolved.guest, "start_line": start_line, "max_lines": max_lines }),
            policy,
            false,
            wasi::io_fuel(size),
        )?;
        Ok(ReadResult {
            path: resolved.rel,
            content: v["content"].as_str().unwrap_or_default().to_owned(),
            lines: v["lines"].as_u64().unwrap_or(0),
            bytes: v["bytes"].as_u64().unwrap_or(0),
            truncated: v["truncated"].as_bool().unwrap_or(false),
        })
    }

    fn write_result(rel: String, v: &Value) -> WriteResult {
        WriteResult {
            path: rel,
            created: v["created"].as_bool().unwrap_or(false),
            added: v["added"].as_u64().unwrap_or(0) as u32,
            removed: v["removed"].as_u64().unwrap_or(0) as u32,
            bytes: v["bytes"].as_u64().unwrap_or(0),
        }
    }

    /// `fs_write`.
    pub fn write(
        &self,
        policy: &PathPolicy,
        path: &str,
        content: &str,
    ) -> SandboxResult<WriteResult> {
        let resolved = policy.resolve(path, Access::Write)?;
        let old = std::fs::metadata(&resolved.host)
            .map(|m| m.len())
            .unwrap_or(0);
        let v = self.call(
            ToolKind::Fs,
            json!({ "op": "write", "path": resolved.guest, "content": content }),
            policy,
            true,
            wasi::io_fuel(old + content.len() as u64) * 4,
        )?;
        Ok(Self::write_result(resolved.rel, &v))
    }

    /// `fs_patch` with a unified diff.
    pub fn patch(&self, policy: &PathPolicy, path: &str, diff: &str) -> SandboxResult<WriteResult> {
        let resolved = policy.resolve(path, Access::Write)?;
        let old = std::fs::metadata(&resolved.host)
            .map(|m| m.len())
            .unwrap_or(0);
        let v = self.call(
            ToolKind::Fs,
            json!({ "op": "patch", "path": resolved.guest, "diff": diff }),
            policy,
            true,
            wasi::io_fuel(old + diff.len() as u64) * 4,
        )?;
        Ok(Self::write_result(resolved.rel, &v))
    }

    /// `fs_list`; protected and unreadable entries are hidden.
    pub fn list(
        &self,
        policy: &PathPolicy,
        path: &str,
        recursive: bool,
    ) -> SandboxResult<Vec<Entry>> {
        let resolved = policy.resolve(path, Access::Read)?;
        let v = self.call(
            ToolKind::Fs,
            json!({ "op": "list", "path": resolved.guest, "recursive": recursive, "max_entries": 2000 }),
            policy,
            false,
            wasi::BASE_FUEL * 4,
        )?;
        let entries = v["entries"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|e| {
                        let rel = rel_of(e["path"].as_str()?);
                        if policy.is_denied(&rel) || policy.resolve(&rel, Access::Read).is_err() {
                            return None;
                        }
                        Some(Entry {
                            path: rel,
                            kind: e["kind"].as_str().unwrap_or("file").to_owned(),
                            size: e["size"].as_u64().unwrap_or(0),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(entries)
    }

    /// Deletes one file.
    pub fn delete(&self, policy: &PathPolicy, path: &str) -> SandboxResult<String> {
        let resolved = policy.resolve(path, Access::Write)?;
        self.call(
            ToolKind::Fs,
            json!({ "op": "delete", "path": resolved.guest }),
            policy,
            true,
            wasi::BASE_FUEL,
        )?;
        Ok(resolved.rel)
    }

    fn ast_paths(policy: &PathPolicy, paths: &[String]) -> SandboxResult<(Vec<String>, u64)> {
        let mut guests = Vec::new();
        let mut bytes = 0;
        for p in paths {
            let r = policy.resolve(p, Access::Read)?;
            let size = std::fs::metadata(&r.host).map(|m| m.len()).unwrap_or(0);
            if size > wasi::AST_MAX_INPUT {
                continue; // generated or minified: skipped by design (ADR-0023)
            }
            bytes += size;
            guests.push(r.guest);
        }
        Ok((guests, bytes))
    }

    /// `ast_symbols`.
    pub fn ast_symbols(&self, policy: &PathPolicy, path: &str) -> SandboxResult<Value> {
        let (guests, bytes) = Self::ast_paths(policy, &[path.to_owned()])?;
        let Some(guest) = guests.first() else {
            return Err(SandboxError::Tool {
                kind: "too_large".into(),
                message: format!("{path} is over 1 MB; generated files are not parsed"),
            });
        };
        let mut v = self.call(
            ToolKind::Ast,
            json!({ "op": "symbols", "path": guest }),
            policy,
            false,
            wasi::ast_fuel(bytes),
        )?;
        relativize(&mut v);
        Ok(v)
    }

    /// `ast_search` with a tree-sitter query.
    pub fn ast_search(
        &self,
        policy: &PathPolicy,
        paths: &[String],
        query: &str,
    ) -> SandboxResult<Value> {
        let (guests, bytes) = Self::ast_paths(policy, paths)?;
        let mut v = self.call(
            ToolKind::Ast,
            json!({ "op": "search", "paths": guests, "query": query }),
            policy,
            false,
            wasi::ast_fuel(bytes),
        )?;
        relativize(&mut v);
        Ok(v)
    }

    /// Symbols whose name contains `name`, across files.
    pub fn find_symbol(
        &self,
        policy: &PathPolicy,
        paths: &[String],
        name: &str,
    ) -> SandboxResult<Value> {
        let (guests, bytes) = Self::ast_paths(policy, paths)?;
        let mut v = self.call(
            ToolKind::Ast,
            json!({ "op": "find_symbol", "paths": guests, "name": name }),
            policy,
            false,
            wasi::ast_fuel(bytes),
        )?;
        relativize(&mut v);
        Ok(v)
    }

    /// Unified diff of in-memory texts (`git_diff`, "Files in this turn").
    pub fn diff(&self, changes: &[FileChange]) -> SandboxResult<DiffResult> {
        let bytes: u64 = changes
            .iter()
            .map(|c| {
                (c.old.as_ref().map_or(0, String::len) + c.new.as_ref().map_or(0, String::len))
                    as u64
            })
            .sum();
        let output = self.host.call(
            ToolKind::Git,
            &json!({ "op": "diff", "files": changes, "context": 3 }),
            None,
            wasi::io_fuel(bytes) * 8,
            wasi::DEADLINE_TICKS,
        )?;
        if let Some(e) = tool_error(&output.value) {
            return Err(e);
        }
        let files = output.value["files"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|f| DiffStat {
                        path: f["path"].as_str().unwrap_or_default().to_owned(),
                        added: f["added"].as_u64().unwrap_or(0) as u32,
                        removed: f["removed"].as_u64().unwrap_or(0) as u32,
                        action: f["action"].as_str().unwrap_or("MODIFIED").to_owned(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(DiffResult {
            diff: output.value["diff"].as_str().unwrap_or_default().to_owned(),
            files,
        })
    }
}

/// Guest paths (`/src/a.rs`) back to workspace-relative ones in a tool reply.
fn relativize(v: &mut Value) {
    match v {
        Value::Object(map) => {
            for (key, value) in map.iter_mut() {
                if key == "path" {
                    if let Value::String(s) = value {
                        *s = rel_of(s);
                    }
                } else {
                    relativize(value);
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(relativize),
        _ => {}
    }
}
