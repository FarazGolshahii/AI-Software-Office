//! `docs/DECISION_LOG.md` (plan P1.8): every approval, override and staffing change, newest
//! first, written into the integration worktree so it travels with the code.

use std::path::{Path, PathBuf};

/// Workspace-relative path of the log.
pub const PATH: &str = "docs/DECISION_LOG.md";

const HEADER: &str = "# Decision log\n\nKept by Sam, the Scrum Master. Every approval, override and staffing change, newest first.\n\n";

/// One decision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecisionEntry {
    /// Local `HH:MM`.
    pub time: String,
    pub text: String,
}

/// Appends decisions to the log file in a worktree.
#[derive(Debug, Clone)]
pub struct DecisionLog {
    file: PathBuf,
}

impl DecisionLog {
    pub fn new(worktree: &Path) -> Self {
        Self {
            file: worktree.join(PATH),
        }
    }

    pub fn path(&self) -> &Path {
        &self.file
    }

    /// Adds `entry` at the top of the list. Returns the whole file.
    pub fn record(&self, entry: &DecisionEntry) -> std::io::Result<String> {
        let current = std::fs::read_to_string(&self.file).unwrap_or_default();
        // Keep whatever someone wrote, below our header.
        let body = current.strip_prefix(HEADER).unwrap_or(current.as_str());
        let line = format!(
            "- **{}** {}\n",
            entry.time,
            entry.text.trim().replace('\n', " ")
        );
        let text = format!("{HEADER}{line}{body}");
        if let Some(parent) = self.file.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&self.file, &text)?;
        Ok(text)
    }

    /// Entries in file order (newest first).
    pub fn entries(&self) -> Vec<DecisionEntry> {
        let text = std::fs::read_to_string(&self.file).unwrap_or_default();
        text.lines()
            .filter_map(|l| {
                let rest = l.strip_prefix("- **")?;
                let (time, text) = rest.split_once("** ")?;
                Some(DecisionEntry {
                    time: time.to_owned(),
                    text: text.to_owned(),
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newest_first_under_one_header() {
        let dir = tempfile::tempdir().unwrap();
        let log = DecisionLog::new(dir.path());
        log.record(&DecisionEntry {
            time: "13:56".into(),
            text: "Approved PRD v2.".into(),
        })
        .unwrap();
        log.record(&DecisionEntry {
            time: "14:02".into(),
            text: "Approved the blueprint.".into(),
        })
        .unwrap();
        let text = std::fs::read_to_string(log.path()).unwrap();
        assert_eq!(text.matches("# Decision log").count(), 1);
        let entries = log.entries();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].time, "14:02");
        assert_eq!(entries[1].text, "Approved PRD v2.");
    }
}
