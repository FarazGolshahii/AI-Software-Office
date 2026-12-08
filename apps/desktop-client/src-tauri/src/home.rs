//! Where the office service keeps its files on this machine (ADR-0019). The rules match
//! `office-daemon`'s `DataDir`, which the test at the bottom checks.

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

/// The control pipe of the default home on Windows (plan §4.3).
pub const DEFAULT_PIPE: &str = r"\\.\pipe\virtual-office-daemon";

/// The office home: `OFFICE_HOME`, else `~/.virtual-office`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Home {
    pub dir: PathBuf,
}

impl Home {
    pub fn resolve() -> Home {
        let dir = std::env::var_os("OFFICE_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(default_home);
        Home { dir }
    }

    pub fn is_default(&self) -> bool {
        self.dir == default_home()
    }

    pub fn logs_dir(&self) -> PathBuf {
        self.dir.join("logs")
    }

    /// The daemon's control channel: a named pipe on Windows, a socket in `run/` elsewhere. A
    /// non-default home gets its own pipe name, so test homes never reach the real daemon.
    pub fn control(&self) -> String {
        if cfg!(windows) {
            if self.is_default() {
                DEFAULT_PIPE.to_owned()
            } else {
                format!("{DEFAULT_PIPE}-{}", short_hash(&self.dir))
            }
        } else {
            self.dir
                .join("run")
                .join("office.sock")
                .display()
                .to_string()
        }
    }
}

fn default_home() -> PathBuf {
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".virtual-office")
}

fn short_hash(path: &Path) -> String {
    let digest = Sha256::digest(path.display().to_string().to_lowercase().as_bytes());
    hex::encode(&digest[..6])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_names_match_the_daemon() {
        for dir in [
            office_daemon::DataDir::default_home(),
            PathBuf::from("/tmp/office-a"),
        ] {
            let ours = Home { dir: dir.clone() };
            let theirs = office_daemon::DataDir::new(dir);
            assert_eq!(ours.control(), theirs.control());
            assert_eq!(ours.logs_dir(), theirs.logs_dir());
        }
    }

    #[test]
    fn homes_get_their_own_channel() {
        let a = Home {
            dir: PathBuf::from("/tmp/office-a"),
        };
        let b = Home {
            dir: PathBuf::from("/tmp/office-b"),
        };
        assert_ne!(a.control(), b.control());
    }
}
