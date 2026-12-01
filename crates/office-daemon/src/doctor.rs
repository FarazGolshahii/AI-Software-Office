//! `office-daemon doctor`: checks this machine and the office home, without changing them.

use std::path::Path;
use std::time::Duration;

use office_sandbox::wasi::{ToolHost, ToolKind, default_tools_dir};

use crate::paths::DataDir;

/// One finding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Level {
    Ok,
    Warn,
    Fail,
}

#[derive(Debug, Clone)]
pub struct Finding {
    pub level: Level,
    pub what: String,
    pub detail: String,
}

fn finding(level: Level, what: &str, detail: impl Into<String>) -> Finding {
    Finding {
        level,
        what: what.to_owned(),
        detail: detail.into(),
    }
}

/// Runs every check.
pub async fn check(data: &DataDir) -> Vec<Finding> {
    let mut out = Vec::new();

    // Home folder.
    match std::fs::create_dir_all(&data.home).and_then(|_| {
        let probe = data.home.join(".doctor-probe");
        std::fs::write(&probe, b"ok")?;
        std::fs::remove_file(probe)
    }) {
        Ok(()) => out.push(finding(
            Level::Ok,
            "Office home",
            data.home.display().to_string(),
        )),
        Err(e) => out.push(finding(
            Level::Fail,
            "Office home",
            format!("{} is not writable: {e}", data.home.display()),
        )),
    }

    // A running daemon?
    let control = data.control();
    match crate::control::request(&control, "health", Duration::from_millis(800)).await {
        Ok(health) => out.push(finding(
            Level::Ok,
            "Daemon",
            format!(
                "running (pid {}, up {} s, {} client(s))",
                health["pid"],
                health["uptime_ms"].as_u64().unwrap_or(0) / 1000,
                health["clients"]
            ),
        )),
        Err(_) => out.push(finding(
            Level::Warn,
            "Daemon",
            format!("not running (control channel {control})"),
        )),
    }

    // Database.
    if data.db().exists() {
        match office_db::Db::open(data.db()) {
            Ok(db) => {
                let summary = db
                    .read(|c| {
                        Ok((
                            office_db::projects::list(c)?.len(),
                            office_db::config::providers(c)?,
                        ))
                    })
                    .await;
                match summary {
                    Ok((projects, providers)) => {
                        out.push(finding(
                            Level::Ok,
                            "Database",
                            format!(
                                "{} · integrity ok · {projects} project(s)",
                                data.db().display()
                            ),
                        ));
                        if providers.is_empty() {
                            out.push(finding(
                                Level::Warn,
                                "Models",
                                "no provider connected yet (Settings → Providers, or Ollama)",
                            ));
                        }
                        let keys = office_llm::KeyringStore::new();
                        for p in providers {
                            let has_key = p.key_ref.as_deref().is_none_or(|r| {
                                matches!(office_llm::SecretStore::get(&keys, r), Ok(Some(_)))
                            });
                            let level = if has_key { Level::Ok } else { Level::Warn };
                            let detail = format!(
                                "{} · {} · {}",
                                p.base_url,
                                p.status,
                                if p.key_ref.is_none() {
                                    "no key needed"
                                } else if has_key {
                                    "key in the system keychain"
                                } else {
                                    "key missing from the keychain"
                                }
                            );
                            out.push(finding(
                                level,
                                &format!("Provider {}", p.display_name),
                                detail,
                            ));
                        }
                    }
                    Err(e) => out.push(finding(Level::Fail, "Database", e.to_string())),
                }
            }
            Err(e) => out.push(finding(
                Level::Fail,
                "Database",
                format!("{}: {e}", data.db().display()),
            )),
        }
    } else {
        out.push(finding(
            Level::Ok,
            "Database",
            "none yet; created on the first start",
        ));
    }

    // WASI tools.
    let dir = default_tools_dir();
    match ToolHost::load(&dir) {
        Ok(host) => {
            let present: Vec<&str> = [ToolKind::Fs, ToolKind::Git, ToolKind::Ast]
                .into_iter()
                .filter(|k| host.has(*k))
                .map(|k| k.file_stem())
                .collect();
            let level = if present.len() == 3 {
                Level::Ok
            } else if present.contains(&"tool-fs") {
                Level::Warn
            } else {
                Level::Fail
            };
            out.push(finding(
                level,
                "File tools (WASI)",
                format!(
                    "{} in {}",
                    if present.is_empty() {
                        "none".into()
                    } else {
                        present.join(", ")
                    },
                    dir.display()
                ),
            ));
        }
        Err(e) => out.push(finding(
            Level::Fail,
            "File tools (WASI)",
            format!("{e} (run `cargo xtask build-wasm`)"),
        )),
    }

    // Programs agents commonly run.
    let env: Vec<(String, String)> = std::env::vars().collect();
    for program in ["node", "npm", "cargo", "git"] {
        match office_sandbox::runner::resolve_program(program, &env, Path::new(".")) {
            Some(p) => out.push(finding(
                Level::Ok,
                &format!("`{program}`"),
                p.display().to_string(),
            )),
            None => out.push(finding(
                Level::Warn,
                &format!("`{program}`"),
                "not on PATH; agents cannot run it",
            )),
        }
    }

    // Disk space where the home lives.
    match office_engine::recovery::free_disk_mb(&data.home) {
        Some(mb) if mb < 500 => out.push(finding(
            Level::Fail,
            "Disk",
            format!("{mb} MB free; the office pauses under 500 MB"),
        )),
        Some(mb) if mb < 2_048 => out.push(finding(Level::Warn, "Disk", format!("{mb} MB free"))),
        Some(mb) => out.push(finding(Level::Ok, "Disk", format!("{} GB free", mb / 1024))),
        None => out.push(finding(Level::Warn, "Disk", "cannot measure free space")),
    }

    // Loopback.
    match tokio::net::TcpListener::bind(("127.0.0.1", 0)).await {
        Ok(_) => out.push(finding(Level::Ok, "Loopback", "can listen on 127.0.0.1")),
        Err(e) => out.push(finding(Level::Fail, "Loopback", e.to_string())),
    }
    out
}

/// Prints the findings; returns `false` when something failed.
pub fn report(findings: &[Finding]) -> bool {
    for f in findings {
        let mark = match f.level {
            Level::Ok => "ok  ",
            Level::Warn => "warn",
            Level::Fail => "FAIL",
        };
        println!("[{mark}] {:<24} {}", f.what, f.detail);
    }
    !findings.iter().any(|f| f.level == Level::Fail)
}
