//! Environment scrubbing for Tier 3 commands (security spec §2.3, SEC-CMD-02).
//!
//! Children start from an empty environment and get only toolchain variables, with `HOME` (and
//! on Windows `USERPROFILE`, `APPDATA`, `LOCALAPPDATA`) pointing at an isolated temporary home.
//! Anything that looks like a credential is dropped even if a toolchain variable carries it.

use std::path::{Path, PathBuf};

use crate::policy::is_secret_name;

/// Variables copied from the daemon's environment when present.
const PASS_THROUGH: &[&str] = &[
    "PATH",
    "PATHEXT",
    "SYSTEMROOT",
    "SYSTEMDRIVE",
    "WINDIR",
    "COMSPEC",
    "NUMBER_OF_PROCESSORS",
    "PROCESSOR_ARCHITECTURE",
    "PROCESSOR_IDENTIFIER",
    "OS",
    "PROGRAMFILES",
    "PROGRAMFILES(X86)",
    "PROGRAMW6432",
    "COMMONPROGRAMFILES",
    "PROGRAMDATA",
    "CARGO_HOME",
    "RUSTUP_HOME",
    "RUSTUP_TOOLCHAIN",
    "GOPATH",
    "GOROOT",
    "JAVA_HOME",
    "NVM_HOME",
    "NVM_SYMLINK",
    "VOLTA_HOME",
    "PNPM_HOME",
    "TZ",
    "SHELL",
    "USER",
    "USERNAME",
    "LOGNAME",
];

/// Builds the child environment from `parent` (normally `std::env::vars()`).
///
/// `real_home` is used only to point toolchains at their install (`~/.cargo`, `~/.rustup`,
/// `~/go`) when the parent environment does not say where they are.
pub fn scrubbed_env(
    parent: impl IntoIterator<Item = (String, String)>,
    sandbox_home: &Path,
    sandbox_tmp: &Path,
    real_home: Option<&Path>,
) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for (key, value) in parent {
        let upper = key.to_ascii_uppercase();
        if !PASS_THROUGH.contains(&upper.as_str()) || is_secret_name(&upper) {
            continue;
        }
        if seen.insert(upper) {
            out.push((key, value));
        }
    }
    let has = |name: &str| out.iter().any(|(k, _)| k.eq_ignore_ascii_case(name));
    let mut extra: Vec<(String, String)> = Vec::new();
    if let Some(home) = real_home {
        for (var, dir) in [
            ("CARGO_HOME", ".cargo"),
            ("RUSTUP_HOME", ".rustup"),
            ("GOPATH", "go"),
        ] {
            let path = home.join(dir);
            if !has(var) && path.exists() {
                extra.push((var.to_owned(), path.display().to_string()));
            }
        }
    }
    let home = sandbox_home.display().to_string();
    let tmp = sandbox_tmp.display().to_string();
    extra.extend(
        [
            ("HOME", home.clone()),
            ("TEMP", tmp.clone()),
            ("TMP", tmp.clone()),
            ("TMPDIR", tmp),
            ("LANG", "en_US.UTF-8".to_owned()),
            ("CI", "1".to_owned()),
            ("TERM", "dumb".to_owned()),
            ("NO_COLOR", "1".to_owned()),
            ("FORCE_COLOR", "0".to_owned()),
            ("NPM_CONFIG_UPDATE_NOTIFIER", "false".to_owned()),
            ("NPM_CONFIG_FUND", "false".to_owned()),
            ("NPM_CONFIG_AUDIT", "false".to_owned()),
            (
                "NPM_CONFIG_CACHE",
                sandbox_home.join("npm-cache").display().to_string(),
            ),
            ("PIP_DISABLE_PIP_VERSION_CHECK", "1".to_owned()),
            ("PYTHONDONTWRITEBYTECODE", "1".to_owned()),
        ]
        .map(|(k, v)| (k.to_owned(), v)),
    );
    if cfg!(windows) {
        extra.extend(
            [
                ("USERPROFILE", home.clone()),
                (
                    "APPDATA",
                    sandbox_home
                        .join("AppData")
                        .join("Roaming")
                        .display()
                        .to_string(),
                ),
                (
                    "LOCALAPPDATA",
                    sandbox_home
                        .join("AppData")
                        .join("Local")
                        .display()
                        .to_string(),
                ),
            ]
            .map(|(k, v)| (k.to_owned(), v)),
        );
    }
    out.extend(extra);
    out
}

/// Creates (if needed) and returns the isolated home and temp folders under `base`.
pub fn sandbox_dirs(base: &Path) -> std::io::Result<(PathBuf, PathBuf)> {
    let home = base.join("home");
    let tmp = base.join("tmp");
    std::fs::create_dir_all(home.join("AppData").join("Roaming"))?;
    std::fs::create_dir_all(home.join("AppData").join("Local"))?;
    std::fs::create_dir_all(&tmp)?;
    Ok((home, tmp))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drops_secrets_and_isolates_home() {
        let parent = vec![
            ("PATH".to_owned(), "/usr/bin".to_owned()),
            ("OPENAI_API_KEY".to_owned(), "sk-1".to_owned()),
            ("ANTHROPIC_API_KEY".to_owned(), "sk-2".to_owned()),
            ("AWS_SECRET_ACCESS_KEY".to_owned(), "x".to_owned()),
            ("SSH_AUTH_SOCK".to_owned(), "/tmp/agent".to_owned()),
            ("GITHUB_TOKEN".to_owned(), "ghp_x".to_owned()),
            ("HOME".to_owned(), "/Users/ceo".to_owned()),
            ("RANDOM_THING".to_owned(), "1".to_owned()),
        ];
        let env = scrubbed_env(parent, Path::new("/sbx/home"), Path::new("/sbx/tmp"), None);
        let get = |k: &str| env.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        assert_eq!(get("PATH"), Some("/usr/bin"));
        assert_eq!(get("HOME"), Some("/sbx/home"));
        assert_eq!(get("CI"), Some("1"));
        for gone in [
            "OPENAI_API_KEY",
            "ANTHROPIC_API_KEY",
            "AWS_SECRET_ACCESS_KEY",
            "SSH_AUTH_SOCK",
            "GITHUB_TOKEN",
            "RANDOM_THING",
        ] {
            assert!(get(gone).is_none(), "{gone}");
        }
        assert_eq!(env.iter().filter(|(k, _)| k == "HOME").count(), 1);
    }
}
