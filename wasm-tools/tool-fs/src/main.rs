//! `tool-fs`: filesystem read, write, list, delete and unified-diff patch inside Wasmtime.
//!
//! WASI P2 command (spike S3, ADR-0023). The workspace is the only preopen, mounted as `/`,
//! read-only or read-write depending on the operation (security spec §2.1). The host's path
//! policy has already checked every path; the preopen is the second wall.
//!
//! Protocol: one JSON request on stdin (`{"op": "read", …}`), one JSON reply on stdout
//! (`{"ok": true, …}` or `{"ok": false, "error": …, "kind": …}`).

use std::io::{Read, Write};
use std::path::Path;

use serde::Deserialize;
use serde_json::{Value, json};
use similar::{ChangeTag, TextDiff};

const DEFAULT_MAX_BYTES: usize = 256 * 1024;
const DEFAULT_MAX_ENTRIES: usize = 2_000;
/// Directories `list --recursive` reports but does not enter.
const SKIP_DIRS: &[&str] = &[
    ".git",
    ".virtual-office",
    "node_modules",
    "target",
    "dist",
    "build",
    ".venv",
    "__pycache__",
    ".next",
];

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Request {
    Read {
        path: String,
        #[serde(default)]
        start_line: Option<usize>,
        #[serde(default)]
        max_lines: Option<usize>,
        #[serde(default)]
        max_bytes: Option<usize>,
    },
    Write {
        path: String,
        content: String,
    },
    Patch {
        path: String,
        diff: String,
    },
    List {
        #[serde(default = "root")]
        path: String,
        #[serde(default)]
        recursive: bool,
        #[serde(default)]
        max_entries: Option<usize>,
    },
    Delete {
        path: String,
    },
    Stat {
        path: String,
    },
}

fn root() -> String {
    "/".to_owned()
}

fn main() {
    let mut input = String::new();
    let reply = match std::io::stdin().read_to_string(&mut input) {
        Ok(_) => match serde_json::from_str::<Request>(&input) {
            Ok(req) => handle(req),
            Err(e) => fail("bad_request", format!("cannot parse request: {e}")),
        },
        Err(e) => fail("io", format!("cannot read stdin: {e}")),
    };
    let mut out = std::io::stdout().lock();
    let _ = out.write_all(reply.to_string().as_bytes());
    let _ = out.flush();
}

fn fail(kind: &str, error: impl Into<String>) -> Value {
    json!({ "ok": false, "kind": kind, "error": error.into() })
}

fn io_fail(path: &str, e: &std::io::Error) -> Value {
    let kind = match e.kind() {
        std::io::ErrorKind::NotFound => "not_found",
        std::io::ErrorKind::PermissionDenied => "denied",
        std::io::ErrorKind::AlreadyExists => "exists",
        _ => "io",
    };
    fail(kind, format!("{path}: {e}"))
}

fn handle(req: Request) -> Value {
    match req {
        Request::Read {
            path,
            start_line,
            max_lines,
            max_bytes,
        } => read(&path, start_line, max_lines, max_bytes.unwrap_or(DEFAULT_MAX_BYTES)),
        Request::Write { path, content } => write(&path, &content),
        Request::Patch { path, diff } => patch(&path, &diff),
        Request::List {
            path,
            recursive,
            max_entries,
        } => list(&path, recursive, max_entries.unwrap_or(DEFAULT_MAX_ENTRIES)),
        Request::Delete { path } => match std::fs::remove_file(&path) {
            Ok(()) => json!({ "ok": true, "path": path }),
            Err(e) => io_fail(&path, &e),
        },
        Request::Stat { path } => match std::fs::symlink_metadata(&path) {
            Ok(m) => json!({
                "ok": true, "path": path, "kind": kind_of(&m.file_type()), "size": m.len(),
            }),
            Err(e) => io_fail(&path, &e),
        },
    }
}

fn kind_of(t: &std::fs::FileType) -> &'static str {
    if t.is_symlink() {
        "symlink"
    } else if t.is_dir() {
        "dir"
    } else {
        "file"
    }
}

fn read(path: &str, start_line: Option<usize>, max_lines: Option<usize>, max_bytes: usize) -> Value {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) => return io_fail(path, &e),
    };
    if bytes.iter().take(8_192).any(|&b| b == 0) {
        return fail("binary", format!("{path} is a binary file ({} bytes)", bytes.len()));
    }
    let text = String::from_utf8_lossy(&bytes);
    let total_lines = text.lines().count();
    let mut body: String = match (start_line, max_lines) {
        (None, None) => text.into_owned(),
        (start, max) => {
            let start = start.unwrap_or(1).max(1);
            text.lines()
                .skip(start - 1)
                .take(max.unwrap_or(usize::MAX))
                .map(|l| format!("{l}\n"))
                .collect()
        }
    };
    let mut truncated = false;
    if body.len() > max_bytes {
        let mut cut = max_bytes;
        while !body.is_char_boundary(cut) {
            cut -= 1;
        }
        body.truncate(cut);
        truncated = true;
    }
    json!({
        "ok": true, "path": path, "content": body, "bytes": bytes.len(),
        "lines": total_lines, "truncated": truncated,
    })
}

fn line_stats(old: &str, new: &str) -> (usize, usize) {
    let diff = TextDiff::from_lines(old, new);
    let mut added = 0;
    let mut removed = 0;
    for change in diff.iter_all_changes() {
        match change.tag() {
            ChangeTag::Insert => added += 1,
            ChangeTag::Delete => removed += 1,
            ChangeTag::Equal => {}
        }
    }
    (added, removed)
}

fn write(path: &str, content: &str) -> Value {
    let previous = std::fs::read(path).ok();
    if let Some(parent) = Path::new(path).parent()
        && let Err(e) = std::fs::create_dir_all(parent)
    {
        return io_fail(path, &e);
    }
    if let Err(e) = std::fs::write(path, content) {
        return io_fail(path, &e);
    }
    let old = previous
        .as_deref()
        .map(String::from_utf8_lossy)
        .unwrap_or_default();
    let (added, removed) = line_stats(&old, content);
    json!({
        "ok": true, "path": path, "bytes": content.len(), "created": previous.is_none(),
        "added": added, "removed": removed,
    })
}

fn list(path: &str, recursive: bool, max_entries: usize) -> Value {
    let mut entries = Vec::new();
    let mut truncated = false;
    let mut stack = vec![path.trim_end_matches('/').to_owned()];
    if stack[0].is_empty() {
        stack[0] = "/".to_owned();
    }
    while let Some(dir) = stack.pop() {
        let read = match std::fs::read_dir(&dir) {
            Ok(r) => r,
            Err(e) if dir == path || (dir == "/" && path == "/") => return io_fail(path, &e),
            Err(_) => continue,
        };
        let mut children: Vec<(String, std::fs::Metadata)> = read
            .filter_map(Result::ok)
            .filter_map(|entry| {
                let name = entry.file_name().to_string_lossy().into_owned();
                let full = if dir == "/" {
                    format!("/{name}")
                } else {
                    format!("{dir}/{name}")
                };
                std::fs::symlink_metadata(&full).ok().map(|m| (full, m))
            })
            .collect();
        children.sort_by(|a, b| a.0.cmp(&b.0));
        for (full, meta) in children.into_iter().rev() {
            let kind = kind_of(&meta.file_type());
            if recursive && kind == "dir" {
                let name = full.rsplit('/').next().unwrap_or_default();
                if !SKIP_DIRS.contains(&name) {
                    stack.push(full.clone());
                }
            }
            if entries.len() >= max_entries {
                truncated = true;
                break;
            }
            entries.push(json!({ "path": full, "kind": kind, "size": meta.len() }));
        }
        if truncated {
            break;
        }
    }
    entries.sort_by(|a, b| a["path"].as_str().cmp(&b["path"].as_str()));
    json!({ "ok": true, "path": path, "entries": entries, "truncated": truncated })
}

// Unified-diff patching --------------------------------------------------------------------------

struct Hunk {
    old_start: usize,
    header: String,
    old_lines: Vec<String>,
    new_lines: Vec<String>,
}

fn parse_hunks(diff: &str) -> Result<Vec<Hunk>, String> {
    let mut hunks: Vec<Hunk> = Vec::new();
    for raw in diff.lines() {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        if let Some(rest) = line.strip_prefix("@@") {
            let spec = rest.split("@@").next().unwrap_or_default().trim();
            let old = spec
                .split_whitespace()
                .find(|p| p.starts_with('-'))
                .ok_or_else(|| format!("bad hunk header `{line}`"))?;
            let old_start = old[1..]
                .split(',')
                .next()
                .unwrap_or("0")
                .parse::<usize>()
                .map_err(|_| format!("bad hunk header `{line}`"))?;
            hunks.push(Hunk {
                old_start,
                header: line.to_owned(),
                old_lines: Vec::new(),
                new_lines: Vec::new(),
            });
            continue;
        }
        let Some(hunk) = hunks.last_mut() else {
            continue; // `diff`, `---`, `+++` headers before the first hunk
        };
        if line.starts_with("--- ") || line.starts_with("+++ ") || line.starts_with("diff ") {
            continue;
        }
        match line.chars().next() {
            Some(' ') => {
                hunk.old_lines.push(line[1..].to_owned());
                hunk.new_lines.push(line[1..].to_owned());
            }
            Some('-') => hunk.old_lines.push(line[1..].to_owned()),
            Some('+') => hunk.new_lines.push(line[1..].to_owned()),
            Some('\\') => {} // "\ No newline at end of file"
            None => {
                // A blank context line whose leading space was stripped.
                hunk.old_lines.push(String::new());
                hunk.new_lines.push(String::new());
            }
            Some(_) => return Err(format!("unexpected line in hunk: `{line}`")),
        }
    }
    if hunks.is_empty() {
        return Err("the diff has no hunks (`@@ -a,b +c,d @@`)".into());
    }
    Ok(hunks)
}

fn matches_at(lines: &[String], at: usize, block: &[String], loose: bool) -> bool {
    at + block.len() <= lines.len()
        && block.iter().enumerate().all(|(i, b)| {
            if loose {
                lines[at + i].trim_end() == b.trim_end()
            } else {
                lines[at + i] == *b
            }
        })
}

fn apply(original: &str, hunks: &[Hunk]) -> Result<String, String> {
    let crlf = original.contains("\r\n");
    let ends_with_newline = original.is_empty() || original.ends_with('\n');
    let mut lines: Vec<String> = original
        .lines()
        .map(|l| l.strip_suffix('\r').unwrap_or(l).to_owned())
        .collect();
    // Lines the previous hunks added (or removed) before the current position.
    let mut offset: isize = 0;
    for (n, hunk) in hunks.iter().enumerate() {
        // Where the hunk's old lines start, and end, in the original numbering.
        let (old_start, old_end) = if hunk.old_lines.is_empty() {
            (hunk.old_start, hunk.old_start) // pure insertion after line `old_start`
        } else {
            (
                hunk.old_start.saturating_sub(1),
                hunk.old_start.saturating_sub(1) + hunk.old_lines.len(),
            )
        };
        let expected = (old_start as isize + offset).clamp(0, lines.len() as isize) as usize;
        let at = if hunk.old_lines.is_empty() {
            expected
        } else if matches_at(&lines, expected, &hunk.old_lines, false) {
            expected
        } else {
            let find = |loose: bool| -> Vec<usize> {
                (0..lines.len())
                    .filter(|&i| matches_at(&lines, i, &hunk.old_lines, loose))
                    .collect()
            };
            let mut found = find(false);
            if found.is_empty() {
                found = find(true);
            }
            match found.as_slice() {
                [one] => *one,
                [] => {
                    let shown = lines.get(expected).map(String::as_str).unwrap_or("<end of file>");
                    return Err(format!(
                        "hunk {} ({}) does not apply: expected `{}` at line {}, found `{}`. Read the file again and send a fresh diff.",
                        n + 1,
                        hunk.header,
                        hunk.old_lines[0],
                        expected + 1,
                        shown
                    ));
                }
                many => {
                    return Err(format!(
                        "hunk {} ({}) matches {} places; add more context lines",
                        n + 1,
                        hunk.header,
                        many.len()
                    ));
                }
            }
        };
        let removed = hunk.old_lines.len();
        lines.splice(at..at + removed, hunk.new_lines.iter().cloned());
        // Re-anchor later hunks to where this one actually landed.
        offset = (at + hunk.new_lines.len()) as isize - old_end as isize;
    }
    let eol = if crlf { "\r\n" } else { "\n" };
    let mut out = lines.join(eol);
    if ends_with_newline && !lines.is_empty() {
        out.push_str(eol);
    }
    Ok(out)
}

fn patch(path: &str, diff: &str) -> Value {
    let hunks = match parse_hunks(diff) {
        Ok(h) => h,
        Err(e) => return fail("bad_patch", e),
    };
    let (original, created) = match std::fs::read(path) {
        Ok(bytes) => (String::from_utf8_lossy(&bytes).into_owned(), false),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (String::new(), true),
        Err(e) => return io_fail(path, &e),
    };
    let updated = match apply(&original, &hunks) {
        Ok(u) => u,
        Err(e) => return fail("patch_conflict", e),
    };
    if let Some(parent) = Path::new(path).parent()
        && let Err(e) = std::fs::create_dir_all(parent)
    {
        return io_fail(path, &e);
    }
    if let Err(e) = std::fs::write(path, &updated) {
        return io_fail(path, &e);
    }
    let (added, removed) = line_stats(&original, &updated);
    json!({
        "ok": true, "path": path, "created": created, "hunks": hunks.len(),
        "added": added, "removed": removed, "bytes": updated.len(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(original: &str, diff: &str) -> Result<String, String> {
        apply(original, &parse_hunks(diff)?)
    }

    #[test]
    fn applies_hunks_in_order_with_offsets() {
        let original = "a\nb\nc\nd\ne\nf\ng\n";
        let diff = "--- a/x\n+++ b/x\n@@ -1,3 +1,4 @@\n a\n+a2\n b\n c\n@@ -5,3 +6,2 @@\n e\n-f\n g\n";
        assert_eq!(run(original, diff).unwrap(), "a\na2\nb\nc\nd\ne\ng\n");
    }

    #[test]
    fn relocates_a_hunk_when_line_numbers_drift() {
        let original = "x\ny\nfn main() {\n    old();\n}\n";
        let diff = "@@ -1,3 +1,3 @@\n fn main() {\n-    old();\n+    new();\n }\n";
        assert_eq!(run(original, diff).unwrap(), "x\ny\nfn main() {\n    new();\n}\n");
    }

    #[test]
    fn keeps_crlf_and_reports_conflicts() {
        let original = "one\r\ntwo\r\n";
        let diff = "@@ -1,2 +1,2 @@\n one\n-two\n+three\n";
        assert_eq!(run(original, diff).unwrap(), "one\r\nthree\r\n");
        let err = run("one\ntwo\n", "@@ -1,2 +1,2 @@\n one\n-zzz\n+three\n").unwrap_err();
        assert!(err.contains("does not apply"), "{err}");
    }

    #[test]
    fn creates_new_files_from_pure_additions() {
        let diff = "--- /dev/null\n+++ b/new.txt\n@@ -0,0 +1,2 @@\n+hello\n+world\n";
        assert_eq!(run("", diff).unwrap(), "hello\nworld\n");
    }

    #[test]
    fn stats_count_lines() {
        assert_eq!(line_stats("a\nb\n", "a\nc\nd\n"), (2, 1));
    }
}
