//! Finding or starting the office service (plan P2.1, ADR-0011). At launch the client probes
//! the control channel; when nothing answers it starts `office-daemon` detached, so the
//! daemon's life does not depend on the window, waits for it to answer and hands the endpoint
//! to the webview.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::Value;

use crate::control;
use crate::home::Home;

/// How long one probe of the control channel may take.
const PROBE_TIMEOUT: Duration = Duration::from_millis(1500);
/// A cold start opens the database and runs migrations; give it time.
const START_TIMEOUT: Duration = Duration::from_secs(20);

/// Errors the webview should not retry on its own start with this, so it can tell the person
/// instead of showing "starting" forever (`data/endpoint.ts`).
pub const STOPPED_PREFIX: &str = "STOPPED: ";

/// What the webview needs to connect (`Endpoint` in `data/messages.ts`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Endpoint {
    pub url: String,
    pub token: String,
}

pub struct Service {
    home: Home,
    /// Held while one caller probes or starts the daemon, so two callers never start two.
    starting: Mutex<()>,
    /// "Quit service" was chosen in this app: no automatic restart until the person asks.
    stopped: AtomicBool,
}

impl Service {
    pub fn new(home: Home) -> Service {
        Service {
            home,
            starting: Mutex::new(()),
            stopped: AtomicBool::new(false),
        }
    }

    /// The running daemon's endpoint, if one answers. Never starts it.
    pub fn probe(&self) -> Option<Endpoint> {
        let reply = control::request(&self.home.control(), "endpoint", PROBE_TIMEOUT).ok()?;
        endpoint_from(&reply)
    }

    /// The daemon's endpoint, starting it first when nothing answers. After "Quit service"
    /// it starts again only when `start` says the person asked (Retry, Open office).
    pub fn ensure(&self, start: bool) -> Result<Endpoint, String> {
        if let Some(endpoint) = self.probe() {
            return Ok(endpoint);
        }
        let _one_at_a_time = self.starting.lock().unwrap_or_else(|e| e.into_inner());
        // Another caller may have started it while this one waited.
        if let Some(endpoint) = self.probe() {
            return Ok(endpoint);
        }
        if start {
            self.stopped.store(false, Ordering::SeqCst);
        }
        if self.stopped.load(Ordering::SeqCst) {
            return Err(format!(
                "{STOPPED_PREFIX}You stopped the office service. Press Retry now to start it again."
            ));
        }
        let bin = daemon_binary().ok_or_else(|| {
            "Could not find office-daemon next to the app. Reinstall AI Office, or set OFFICE_DAEMON_BIN to the daemon's path.".to_owned()
        })?;
        spawn_detached(&bin).map_err(|e| {
            format!(
                "Could not start the office service ({}): {e}",
                bin.display()
            )
        })?;
        let deadline = Instant::now() + START_TIMEOUT;
        while Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(100));
            if let Some(endpoint) = self.probe() {
                return Ok(endpoint);
            }
        }
        Err(format!(
            "The office service did not answer within {} s. Its log is in {}.",
            START_TIMEOUT.as_secs(),
            self.home.logs_dir().display()
        ))
    }

    /// Stops the daemon ("Quit service") and keeps it stopped until the person asks again.
    pub fn shutdown(&self) -> Result<(), String> {
        self.stopped.store(true, Ordering::SeqCst);
        match control::request(&self.home.control(), "shutdown", PROBE_TIMEOUT) {
            Ok(reply) if reply.get("ok") == Some(&Value::Bool(true)) => Ok(()),
            Ok(reply) => Err(format!(
                "The office service did not stop: {}",
                reply
                    .get("error")
                    .and_then(Value::as_str)
                    .unwrap_or("no reason given")
            )),
            Err(e) if control::absent(&e) => Ok(()),
            Err(e) => Err(format!("The office service did not stop: {e}")),
        }
    }

    /// The person opened the office again: starting the daemon is allowed once more.
    pub fn allow_start(&self) {
        self.stopped.store(false, Ordering::SeqCst);
    }

    #[cfg(test)]
    pub fn stopped_by_you(&self) -> bool {
        self.stopped.load(Ordering::SeqCst)
    }
}

fn endpoint_from(reply: &Value) -> Option<Endpoint> {
    if reply.get("ok") != Some(&Value::Bool(true)) {
        return None;
    }
    Some(Endpoint {
        url: reply.get("url")?.as_str()?.to_owned(),
        token: reply.get("token")?.as_str()?.to_owned(),
    })
}

/// `OFFICE_DAEMON_BIN`, then the sidecar next to the app, then `PATH`.
fn daemon_binary() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("OFFICE_DAEMON_BIN") {
        return Some(PathBuf::from(path));
    }
    let name = if cfg!(windows) {
        "office-daemon.exe"
    } else {
        "office-daemon"
    };
    // Installed: the bundler puts the sidecar beside the app's binary (`bundle.externalBin`).
    // Development: cargo builds both into the same target folder.
    let beside = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join(name)));
    if let Some(path) = beside.filter(|p| p.is_file()) {
        return Some(path);
    }
    let paths = std::env::var_os("PATH")?;
    std::env::split_paths(&paths)
        .map(|dir| dir.join(name))
        .find(|p| p.is_file())
}

/// Starts the daemon in a process group and session of its own, with no console and no
/// inherited handles, so closing the window, a terminal or the client leaves it running.
fn spawn_detached(bin: &Path) -> std::io::Result<()> {
    let mut cmd = Command::new(bin);
    cmd.arg("serve");
    // `tauri dev` loads the page from the Vite server, whose origin only `--dev` accepts.
    if cfg!(debug_assertions) {
        cmd.arg("--dev");
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
        const ERROR_ACCESS_DENIED: i32 = 5;
        let flags = DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW;
        // Leave the client's job object as well, so a terminal or an IDE that started the app
        // does not take the daemon down with it. Some jobs forbid that; then stay inside.
        cmd.creation_flags(flags | CREATE_BREAKAWAY_FROM_JOB);
        match cmd.spawn() {
            Ok(_) => return Ok(()),
            Err(e) if e.raw_os_error() == Some(ERROR_ACCESS_DENIED) => {
                cmd.creation_flags(flags);
            }
            Err(e) => return Err(e),
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // SAFETY: `setsid` is async-signal-safe and touches no memory of the parent; it is the
        // only call made between fork and exec.
        unsafe {
            cmd.pre_exec(|| {
                if libc::setsid() == -1 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
    }
    cmd.spawn().map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_the_control_channel_endpoint() {
        let reply =
            json!({ "ok": true, "url": "ws://127.0.0.1:5123/v1", "port": 5123, "token": "abc" });
        assert_eq!(
            endpoint_from(&reply),
            Some(Endpoint {
                url: "ws://127.0.0.1:5123/v1".into(),
                token: "abc".into()
            })
        );
        assert_eq!(endpoint_from(&json!({ "ok": false, "error": "x" })), None);
        assert_eq!(endpoint_from(&json!({ "ok": true })), None);
    }

    #[test]
    fn a_stopped_service_stays_stopped_until_asked() {
        // A home nobody serves: the probe finds nothing and, once stopped, nothing starts.
        let home = Home {
            dir: std::env::temp_dir().join("virtual-office-shell-test-stopped"),
        };
        let service = Service::new(home);
        service
            .shutdown()
            .expect("stopping an absent daemon is fine");
        assert!(service.stopped_by_you());
        let err = service.ensure(false).unwrap_err();
        assert!(err.starts_with(STOPPED_PREFIX), "{err}");
        service.allow_start();
        assert!(!service.stopped_by_you());
    }
}
