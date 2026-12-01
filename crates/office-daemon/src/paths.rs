//! Where the daemon keeps its files (ADR-0019):
//!
//! ```text
//! ~/.virtual-office/
//!   office.db            all projects (SQLite, WAL)
//!   daemon.lock          single-instance lock (holds the pid)
//!   run/endpoint.json    ws URL + per-launch token, readable by you only
//!   run/office.sock      control socket (macOS / Linux); Windows uses a named pipe
//!   logs/daemon.log      redacted log
//!   templates/           role templates and team presets (yours to edit)
//!   sandbox/<project>/   isolated HOME and TMP for agent commands
//! ```

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

/// The default Windows control pipe (plan §4.3).
pub const DEFAULT_PIPE: &str = r"\\.\pipe\virtual-office-daemon";

/// The data directory layout.
#[derive(Debug, Clone)]
pub struct DataDir {
    pub home: PathBuf,
}

impl DataDir {
    /// `--home`, then `OFFICE_HOME`, then `~/.virtual-office`.
    pub fn resolve(explicit: Option<PathBuf>) -> DataDir {
        let home = explicit
            .or_else(|| std::env::var_os("OFFICE_HOME").map(PathBuf::from))
            .unwrap_or_else(Self::default_home);
        DataDir { home }
    }

    pub fn new(home: impl Into<PathBuf>) -> DataDir {
        DataDir { home: home.into() }
    }

    pub fn default_home() -> PathBuf {
        dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".virtual-office")
    }

    pub fn is_default(&self) -> bool {
        self.home == Self::default_home()
    }

    /// Creates the folders the daemon writes to.
    pub fn create(&self) -> std::io::Result<()> {
        for dir in [self.home.clone(), self.run_dir(), self.logs_dir()] {
            std::fs::create_dir_all(dir)?;
        }
        Ok(())
    }

    pub fn db(&self) -> PathBuf {
        self.home.join("office.db")
    }

    pub fn lock_file(&self) -> PathBuf {
        self.home.join("daemon.lock")
    }

    pub fn run_dir(&self) -> PathBuf {
        self.home.join("run")
    }

    pub fn endpoint_file(&self) -> PathBuf {
        self.run_dir().join("endpoint.json")
    }

    pub fn logs_dir(&self) -> PathBuf {
        self.home.join("logs")
    }

    /// The control channel: a named pipe on Windows, a socket in `run/` elsewhere. A
    /// non-default home gets its own pipe name so several homes (tests) can run at once.
    pub fn control(&self) -> String {
        if cfg!(windows) {
            if self.is_default() {
                DEFAULT_PIPE.to_owned()
            } else {
                format!("{DEFAULT_PIPE}-{}", short_hash(&self.home))
            }
        } else {
            self.run_dir().join("office.sock").display().to_string()
        }
    }
}

fn short_hash(path: &Path) -> String {
    let digest = Sha256::digest(path.display().to_string().to_lowercase().as_bytes());
    hex::encode(&digest[..6])
}

/// Writes `contents` atomically, readable by the current user only where the OS allows it.
pub fn write_private(path: &Path, contents: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, contents)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
    }
    // On Windows the file inherits the profile folder's ACL (you, SYSTEM, administrators).
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_and_control_names() {
        let dir = DataDir::new("/tmp/office-a");
        assert!(dir.db().ends_with("office.db"));
        assert!(
            dir.endpoint_file().ends_with("run/endpoint.json")
                || dir.endpoint_file().ends_with(r"run\endpoint.json")
        );
        let other = DataDir::new("/tmp/office-b");
        assert_ne!(
            dir.control(),
            other.control(),
            "each home has its own control channel"
        );
        if cfg!(windows) {
            assert!(dir.control().starts_with(DEFAULT_PIPE));
        }
    }
}
