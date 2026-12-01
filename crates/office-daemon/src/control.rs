//! The control channel (plan §4.3): `\\.\pipe\virtual-office-daemon` on Windows,
//! `~/.virtual-office/run/office.sock` elsewhere. One JSON object per line each way:
//!
//! ```text
//! → {"cmd":"health"}      ← {"ok":true,"status":"running","pid":…,"uptime_ms":…,…}
//! → {"cmd":"version"}     ← {"ok":true,"version":"0.1.0","protocol":1}
//! → {"cmd":"endpoint"}    ← {"ok":true,"url":"ws://127.0.0.1:…/v1","port":…,"token":"…"}
//! → {"cmd":"shutdown"}    ← {"ok":true,"status":"stopping"}
//! ```
//!
//! The desktop client probes it at launch (spawning the daemon when it is absent), the tray
//! uses `shutdown` for "Quit service", and `office-daemon ctl` speaks it from a terminal.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use office_protocol::{DAEMON_VERSION, PROTOCOL_VERSION};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio_util::sync::CancellationToken;

use crate::server::ServerState;

/// What the control channel answers from.
pub struct ControlState {
    pub server: Arc<ServerState>,
    pub url: String,
    pub port: u16,
    pub started: Instant,
    pub shutdown: CancellationToken,
}

impl ControlState {
    pub fn answer(&self, request: &Value) -> Value {
        match request.get("cmd").and_then(Value::as_str).unwrap_or("") {
            "health" => json!({
                "ok": true,
                "status": "running",
                "version": DAEMON_VERSION,
                "protocol": PROTOCOL_VERSION,
                "pid": std::process::id(),
                "uptime_ms": self.started.elapsed().as_millis() as u64,
                "clients": self.server.clients.load(Ordering::Relaxed),
                "active_streams": self.server.engine.active_streams(),
                "active_project": self.server.engine.active_project(),
                "rss_bytes": crate::daemon::rss_bytes(),
            }),
            "version" => {
                json!({ "ok": true, "version": DAEMON_VERSION, "protocol": PROTOCOL_VERSION })
            }
            "endpoint" => {
                json!({ "ok": true, "url": self.url, "port": self.port, "token": self.server.token })
            }
            "shutdown" => {
                tracing::info!("shutdown requested on the control channel");
                self.shutdown.cancel();
                json!({ "ok": true, "status": "stopping" })
            }
            other => {
                json!({ "ok": false, "error": format!("unknown command `{other}` (health, version, endpoint, shutdown)") })
            }
        }
    }
}

async fn session<S: AsyncRead + AsyncWrite + Unpin>(
    stream: S,
    state: Arc<ControlState>,
) -> std::io::Result<()> {
    let (read, mut write) = tokio::io::split(stream);
    let mut lines = BufReader::new(read).lines();
    while let Some(line) = lines.next_line().await? {
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(request) => state.answer(&request),
            Err(e) => json!({ "ok": false, "error": format!("not JSON: {e}") }),
        };
        let mut text = reply.to_string();
        text.push('\n');
        write.write_all(text.as_bytes()).await?;
        write.flush().await?;
    }
    Ok(())
}

/// The control channel, bound and ready for clients.
pub struct Listener {
    name: String,
    #[cfg(windows)]
    server: tokio::net::windows::named_pipe::NamedPipeServer,
    #[cfg(unix)]
    listener: tokio::net::UnixListener,
}

impl Listener {
    /// Binds the channel. Clients can connect as soon as this returns, which is why the daemon
    /// binds it before writing `run/endpoint.json`.
    #[cfg(windows)]
    pub fn bind(name: String) -> std::io::Result<Listener> {
        use tokio::net::windows::named_pipe::ServerOptions;
        // `first_pipe_instance` fails when another process already serves this name.
        let server = ServerOptions::new()
            .first_pipe_instance(true)
            .reject_remote_clients(true)
            .create(&name)?;
        Ok(Listener { name, server })
    }

    /// Binds the channel. Clients can connect as soon as this returns, which is why the daemon
    /// binds it before writing `run/endpoint.json`.
    #[cfg(unix)]
    pub fn bind(name: String) -> std::io::Result<Listener> {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::remove_file(&name);
        let listener = tokio::net::UnixListener::bind(&name)?;
        std::fs::set_permissions(&name, std::fs::Permissions::from_mode(0o600))?;
        Ok(Listener { name, listener })
    }

    /// Serves the control channel until `stop` fires.
    #[cfg(windows)]
    pub async fn serve(
        self,
        state: Arc<ControlState>,
        stop: CancellationToken,
    ) -> std::io::Result<()> {
        use tokio::net::windows::named_pipe::ServerOptions;
        let Listener { name, mut server } = self;
        loop {
            tokio::select! {
                _ = stop.cancelled() => return Ok(()),
                connected = server.connect() => connected?,
            }
            let client = server;
            server = ServerOptions::new()
                .reject_remote_clients(true)
                .create(&name)?;
            let state = state.clone();
            tokio::spawn(async move {
                if let Err(e) = session(client, state).await {
                    tracing::debug!("control session ended: {e}");
                }
            });
        }
    }

    /// Serves the control channel until `stop` fires.
    #[cfg(unix)]
    pub async fn serve(
        self,
        state: Arc<ControlState>,
        stop: CancellationToken,
    ) -> std::io::Result<()> {
        loop {
            let (stream, _) = tokio::select! {
                _ = stop.cancelled() => {
                    let _ = std::fs::remove_file(&self.name);
                    return Ok(());
                }
                accepted = self.listener.accept() => accepted?,
            };
            let state = state.clone();
            tokio::spawn(async move {
                if let Err(e) = session(stream, state).await {
                    tracing::debug!("control session ended: {e}");
                }
            });
        }
    }
}

/// Sends one request to a running daemon and returns its answer.
pub async fn request(control: &str, cmd: &str, timeout: Duration) -> std::io::Result<Value> {
    tokio::time::timeout(timeout, async {
        let stream = connect(control).await?;
        let (read, mut write) = tokio::io::split(stream);
        let mut line = json!({ "cmd": cmd }).to_string();
        line.push('\n');
        write.write_all(line.as_bytes()).await?;
        write.flush().await?;
        let mut lines = BufReader::new(read).lines();
        let reply = lines.next_line().await?.ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "the daemon closed the channel",
            )
        })?;
        serde_json::from_str(&reply)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
    })
    .await
    .map_err(|_| std::io::Error::new(std::io::ErrorKind::TimedOut, "the daemon did not answer"))?
}

#[cfg(windows)]
async fn connect(name: &str) -> std::io::Result<tokio::net::windows::named_pipe::NamedPipeClient> {
    use tokio::net::windows::named_pipe::ClientOptions;
    const ERROR_PIPE_BUSY: i32 = 231;
    loop {
        match ClientOptions::new().open(name) {
            Ok(client) => return Ok(client),
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY) => {
                tokio::time::sleep(Duration::from_millis(20)).await
            }
            Err(e) => return Err(e),
        }
    }
}

#[cfg(unix)]
async fn connect(path: &str) -> std::io::Result<tokio::net::UnixStream> {
    tokio::net::UnixStream::connect(path).await
}
