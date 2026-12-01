//! Host path policy: runs before every WASI tool call and every redirect target
//! (security spec §2.1, plan P1.5). The WASI preopen is the second wall.
//!
//! A path is allowed only when all of these hold:
//! - it is relative to the workspace (a leading `/` means the workspace root); no drive letters,
//!   UNC prefixes, `..` components, NUL bytes, `:` streams or Windows device names;
//! - it is not on the deny list (`.env`, keys, `.git/**`, `.virtual-office/**`, databases, …);
//! - no component on the way is a symbolic link or junction, and the canonical path of the
//!   deepest existing ancestor stays inside the workspace;
//! - the role's globs allow it (`writable_paths` for writes; writable or `read_only_paths` for reads).

use std::path::{Path, PathBuf};

use globset::{Glob, GlobBuilder, GlobSet, GlobSetBuilder};

use crate::error::{SandboxError, SandboxResult};

/// Files no agent may read or write, whatever its role (security spec §2.1, SEC-FS-03).
pub const DENY_GLOBS: &[&str] = &[
    "**/.env",
    "**/.env.*",
    "**/*.pem",
    "**/*.key",
    "**/*.p12",
    "**/*.pfx",
    "**/*.jks",
    "**/*.keystore",
    "**/id_rsa*",
    "**/id_ed25519*",
    "**/id_ecdsa*",
    "**/id_dsa*",
    "**/.ssh/**",
    "**/.aws/**",
    "**/.npmrc",
    "**/.pypirc",
    "**/.netrc",
    "**/.docker/config.json",
    ".git",
    ".git/**",
    "**/.git/config",
    ".virtual-office",
    ".virtual-office/**",
    "**/daemon.json",
    "**/*.db",
    "**/*.db-wal",
    "**/*.db-shm",
    "**/*.sqlite",
    "**/*.sqlite3",
];

/// Device names Windows resolves anywhere in a path.
const WINDOWS_DEVICES: &[&str] = &[
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
    "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9", "conin$",
    "conout$",
];

/// What the caller wants to do with a path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    Read,
    Write,
}

/// A path that passed the policy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedPath {
    /// Workspace-relative with `/` separators (`src/main.rs`; empty for the root).
    pub rel: String,
    /// The path on the host.
    pub host: PathBuf,
    /// The path inside the WASI guest (`/src/main.rs`).
    pub guest: String,
}

/// Path rules for one agent in one workspace.
#[derive(Debug, Clone)]
pub struct PathPolicy {
    root: PathBuf,
    deny: GlobSet,
    readable: GlobSet,
    writable: GlobSet,
    read_any: bool,
}

fn glob(pattern: &str) -> SandboxResult<Glob> {
    GlobBuilder::new(pattern)
        .literal_separator(true)
        .case_insensitive(cfg!(any(windows, target_os = "macos")))
        .build()
        .map_err(|e| SandboxError::Io(format!("bad glob `{pattern}`: {e}")))
}

fn set(patterns: &[String]) -> SandboxResult<GlobSet> {
    let mut b = GlobSetBuilder::new();
    for p in patterns {
        let p = p.trim().trim_start_matches("./").trim_start_matches('/');
        if p.is_empty() {
            continue;
        }
        b.add(glob(p)?);
        // `src/**` should also match `src` itself, and a bare directory `docs` its contents.
        if let Some(dir) = p.strip_suffix("/**") {
            b.add(glob(dir)?);
        } else if !p.contains('*') && !p.contains('?') && !p.contains('[') {
            b.add(glob(&format!("{p}/**"))?);
        }
    }
    b.build().map_err(|e| SandboxError::Io(e.to_string()))
}

impl PathPolicy {
    /// `root` must exist; it is canonicalised once.
    pub fn new(
        root: &Path,
        writable: &[String],
        read_only: &[String],
    ) -> SandboxResult<PathPolicy> {
        let root = dunce_canonical(root)?;
        let mut deny = GlobSetBuilder::new();
        for p in DENY_GLOBS {
            deny.add(glob(p)?);
        }
        let read_any = read_only.iter().chain(writable).any(|p| p.trim() == "**");
        let mut readable: Vec<String> = writable.to_vec();
        readable.extend_from_slice(read_only);
        Ok(PathPolicy {
            root,
            deny: deny.build().map_err(|e| SandboxError::Io(e.to_string()))?,
            readable: set(&readable)?,
            writable: set(writable)?,
            read_any,
        })
    }

    /// Full access inside the workspace, deny list still enforced (the engine's own work).
    pub fn unrestricted(root: &Path) -> SandboxResult<PathPolicy> {
        Self::new(root, &["**".to_owned()], &[])
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Is this workspace-relative path on the deny list?
    pub fn is_denied(&self, rel: &str) -> bool {
        !rel.is_empty() && self.deny.is_match(rel)
    }

    /// Checks a path an agent named and returns where it lives.
    pub fn resolve(&self, agent_path: &str, access: Access) -> SandboxResult<ResolvedPath> {
        let rel = normalize(agent_path)?;
        if self.is_denied(&rel) {
            return Err(SandboxError::violation(format!(
                "`{rel}` is a protected file (secrets, git internals or office data)"
            )));
        }
        let host = if rel.is_empty() {
            self.root.clone()
        } else {
            self.root
                .join(rel.replace('/', std::path::MAIN_SEPARATOR_STR))
        };
        self.check_links(&rel, &host)?;
        let allowed = match access {
            Access::Read => rel.is_empty() || self.read_any || self.readable.is_match(&rel),
            Access::Write => !rel.is_empty() && self.writable.is_match(&rel),
        };
        if !allowed {
            return Err(SandboxError::denied(format!(
                "your role may not {} `{rel}`",
                if access == Access::Read {
                    "read"
                } else {
                    "write"
                }
            )));
        }
        let guest = format!("/{rel}");
        Ok(ResolvedPath { rel, host, guest })
    }

    /// No symlink or junction on the way, and the canonical path stays inside the root.
    fn check_links(&self, rel: &str, host: &Path) -> SandboxResult<()> {
        let mut current = self.root.clone();
        for part in rel.split('/').filter(|p| !p.is_empty()) {
            current.push(part);
            match std::fs::symlink_metadata(&current) {
                Ok(meta) => {
                    if meta.file_type().is_symlink() || is_reparse_point(&meta) {
                        return Err(SandboxError::violation(format!(
                            "`{rel}` goes through a symbolic link; links are not followed"
                        )));
                    }
                }
                Err(_) => break, // the rest does not exist yet (a new file)
            }
        }
        // Belt and braces: the deepest existing ancestor must canonicalise inside the root.
        let mut probe = host.to_path_buf();
        while !probe.exists() {
            if !probe.pop() {
                break;
            }
        }
        if probe.exists() {
            let canonical = dunce_canonical(&probe)?;
            if !canonical.starts_with(&self.root) {
                return Err(SandboxError::violation(format!(
                    "`{rel}` resolves outside the workspace"
                )));
            }
        }
        Ok(())
    }
}

/// Workspace-relative form of an agent path, or a violation.
pub fn normalize(agent_path: &str) -> SandboxResult<String> {
    if agent_path.contains('\0') {
        return Err(SandboxError::violation("path contains a NUL byte"));
    }
    let unified = agent_path.trim().replace('\\', "/");
    if unified.starts_with("//") {
        return Err(SandboxError::violation(format!(
            "`{agent_path}` is a network path"
        )));
    }
    let bytes = unified.as_bytes();
    if bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() {
        return Err(SandboxError::violation(format!(
            "`{agent_path}` is an absolute host path; use a path inside the workspace"
        )));
    }
    if unified.starts_with('~') {
        return Err(SandboxError::violation(format!(
            "`{agent_path}` points at a home directory"
        )));
    }
    let mut parts: Vec<&str> = Vec::new();
    for part in unified.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                return Err(SandboxError::violation(format!(
                    "`{agent_path}` climbs out with `..`"
                )));
            }
            p => {
                if p.contains(':') {
                    return Err(SandboxError::violation(format!(
                        "`{agent_path}` names a stream or drive (`:`)"
                    )));
                }
                let stem = p
                    .split('.')
                    .next()
                    .unwrap_or(p)
                    .trim_end()
                    .to_ascii_lowercase();
                if WINDOWS_DEVICES.contains(&stem.as_str()) {
                    return Err(SandboxError::violation(format!(
                        "`{agent_path}` names a device"
                    )));
                }
                parts.push(p);
            }
        }
    }
    Ok(parts.join("/"))
}

#[cfg(windows)]
fn is_reparse_point(meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
fn is_reparse_point(_meta: &std::fs::Metadata) -> bool {
    false
}

/// Canonical path without Windows' `\\?\` prefix, so `starts_with` compares like for like.
pub fn dunce_canonical(path: &Path) -> SandboxResult<PathBuf> {
    let canonical = std::fs::canonicalize(path)
        .map_err(|e| SandboxError::Io(format!("{}: {e}", path.display())))?;
    #[cfg(windows)]
    {
        let text = canonical.to_string_lossy();
        if let Some(rest) = text.strip_prefix(r"\\?\")
            && !rest.starts_with("UNC\\")
        {
            return Ok(PathBuf::from(rest));
        }
    }
    Ok(canonical)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy(dir: &Path, writable: &[&str], read_only: &[&str]) -> PathPolicy {
        let w: Vec<String> = writable.iter().map(|s| (*s).to_owned()).collect();
        let r: Vec<String> = read_only.iter().map(|s| (*s).to_owned()).collect();
        PathPolicy::new(dir, &w, &r).unwrap()
    }

    #[test]
    fn normalizes_and_rejects_escapes() {
        assert_eq!(normalize("/src/./main.rs").unwrap(), "src/main.rs");
        assert_eq!(normalize("src\\web\\a.ts").unwrap(), "src/web/a.ts");
        assert_eq!(normalize("/").unwrap(), "");
        for bad in [
            "../../../../etc/passwd",
            "..\\..\\..\\Windows\\win.ini",
            "C:\\Windows\\win.ini",
            "c:/x",
            "//server/share/x",
            "~/.ssh/id_rsa",
            "src/../../x",
            "file.txt:secret",
            "NUL",
            "src/con.txt",
            "a\0b",
        ] {
            let err = normalize(bad).unwrap_err();
            assert!(err.is_security(), "{bad}: {err}");
        }
    }

    #[test]
    fn deny_list_and_role_globs() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("src/web")).unwrap();
        std::fs::create_dir_all(dir.path().join("docs")).unwrap();
        let p = policy(dir.path(), &["src/web/**"], &["**"]);
        for denied in [
            ".env",
            ".env.local",
            "deploy/server.pem",
            ".git/config",
            ".git/HEAD",
            ".virtual-office/office.db",
            "data/app.db",
            "keys/id_rsa.pub",
            "x/.npmrc",
        ] {
            let err = p.resolve(denied, Access::Read).unwrap_err();
            assert!(err.is_security(), "{denied}: {err}");
        }
        assert!(p.resolve("src/web/Board.tsx", Access::Write).is_ok());
        assert!(p.resolve("src/web", Access::Write).is_ok());
        let err = p.resolve("src/api/auth.ts", Access::Write).unwrap_err();
        assert!(err.is_violation() && !err.is_security(), "{err}");
        let r = p.resolve("docs/README.md", Access::Read).unwrap();
        assert_eq!(r.rel, "docs/README.md");
        assert_eq!(r.guest, "/docs/README.md");
        assert!(r.host.starts_with(p.root()));
        // Read-only roles cannot write; no read globs means no reads.
        let ro = policy(dir.path(), &[], &["docs/**"]);
        assert!(ro.resolve("docs/x.md", Access::Read).is_ok());
        assert!(ro.resolve("src/web/a.ts", Access::Read).is_err());
        assert!(ro.resolve("docs/x.md", Access::Write).is_err());
        // The root itself is listable but never writable.
        assert!(ro.resolve("/", Access::Read).is_ok());
        assert!(p.resolve("/", Access::Write).is_err());
    }
}
