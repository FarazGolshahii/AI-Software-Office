//! `tool-git`: unified diffs for turns and task branches, computed inside Wasmtime.
//!
//! Repository plumbing (trees, commits, refs, snapshots) stays on the host in `gix` (spike S5,
//! ADR-0010). The host hands this tool the old and new text of each changed path; the diff of
//! untrusted file content then runs under fuel and memory limits.
//!
//! Protocol: `{"op":"diff","files":[{"path","old","new"}],"context":3}` on stdin; the unified
//! diff and per-file line counts on stdout.

use std::io::{Read, Write};

use serde::Deserialize;
use serde_json::{Value, json};
use similar::{ChangeTag, TextDiff};

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Request {
    Diff {
        files: Vec<FileChange>,
        #[serde(default = "three")]
        context: usize,
    },
    Stats {
        files: Vec<FileChange>,
    },
}

#[derive(Deserialize)]
struct FileChange {
    path: String,
    /// `None` for an added file.
    #[serde(default)]
    old: Option<String>,
    /// `None` for a deleted file.
    #[serde(default)]
    new: Option<String>,
}

fn three() -> usize {
    3
}

fn main() {
    let mut input = String::new();
    let reply = match std::io::stdin().read_to_string(&mut input) {
        Ok(_) => match serde_json::from_str::<Request>(&input) {
            Ok(req) => handle(req),
            Err(e) => json!({ "ok": false, "kind": "bad_request", "error": format!("cannot parse request: {e}") }),
        },
        Err(e) => json!({ "ok": false, "kind": "io", "error": e.to_string() }),
    };
    let mut out = std::io::stdout().lock();
    let _ = out.write_all(reply.to_string().as_bytes());
    let _ = out.flush();
}

fn stats(old: &str, new: &str) -> (usize, usize) {
    let mut added = 0;
    let mut removed = 0;
    for change in TextDiff::from_lines(old, new).iter_all_changes() {
        match change.tag() {
            ChangeTag::Insert => added += 1,
            ChangeTag::Delete => removed += 1,
            ChangeTag::Equal => {}
        }
    }
    (added, removed)
}

fn handle(req: Request) -> Value {
    match req {
        Request::Diff { files, context } => {
            let mut text = String::new();
            let mut per_file = Vec::new();
            for f in &files {
                let old = f.old.as_deref().unwrap_or("");
                let new = f.new.as_deref().unwrap_or("");
                if f.old.is_some() && f.new.is_some() && old == new {
                    continue;
                }
                let (a, b) = (
                    if f.old.is_some() { format!("a/{}", f.path) } else { "/dev/null".to_owned() },
                    if f.new.is_some() { format!("b/{}", f.path) } else { "/dev/null".to_owned() },
                );
                text.push_str(&format!("diff --git a/{0} b/{0}\n", f.path));
                if f.old.is_none() {
                    text.push_str("new file mode 100644\n");
                } else if f.new.is_none() {
                    text.push_str("deleted file mode 100644\n");
                }
                let diff = TextDiff::from_lines(old, new);
                let unified = diff
                    .unified_diff()
                    .context_radius(context)
                    .header(&a, &b)
                    .to_string();
                text.push_str(&unified);
                if !text.ends_with('\n') {
                    text.push('\n');
                }
                let (added, removed) = stats(old, new);
                per_file.push(json!({ "path": f.path, "added": added, "removed": removed,
                    "action": if f.old.is_none() { "CREATED" } else if f.new.is_none() { "DELETED" } else { "MODIFIED" } }));
            }
            json!({ "ok": true, "diff": text, "files": per_file })
        }
        Request::Stats { files } => {
            let per_file: Vec<Value> = files
                .iter()
                .map(|f| {
                    let (added, removed) =
                        stats(f.old.as_deref().unwrap_or(""), f.new.as_deref().unwrap_or(""));
                    json!({ "path": f.path, "added": added, "removed": removed })
                })
                .collect();
            json!({ "ok": true, "files": per_file })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unified_diff_with_headers_and_stats() {
        let reply = handle(Request::Diff {
            files: vec![
                FileChange { path: "src/a.ts".into(), old: Some("x\ny\n".into()), new: Some("x\nz\n".into()) },
                FileChange { path: "src/new.ts".into(), old: None, new: Some("hello\n".into()) },
                FileChange { path: "same.txt".into(), old: Some("s\n".into()), new: Some("s\n".into()) },
            ],
            context: 3,
        });
        let diff = reply["diff"].as_str().unwrap();
        assert!(diff.contains("diff --git a/src/a.ts b/src/a.ts\n--- a/src/a.ts\n+++ b/src/a.ts\n"));
        assert!(diff.contains("-y\n+z\n"));
        assert!(diff.contains("new file mode 100644\n--- /dev/null\n+++ b/src/new.ts\n"));
        assert!(!diff.contains("same.txt"));
        assert_eq!(reply["files"][0]["added"], 1);
        assert_eq!(reply["files"][1]["action"], "CREATED");
    }
}
