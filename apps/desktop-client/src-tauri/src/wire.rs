//! A small blocking client for the daemon's WebSocket (ADR-0011), used by the tray (pause and
//! resume) and by the notification relay while the window is closed. The webview keeps its
//! own client in a SharedWorker.

use std::io::ErrorKind;
use std::net::TcpStream;
use std::time::{Duration, Instant};

use office_protocol::{
    ClientCommand, ClientFrame, CommandResult, Envelope, OfficeSnapshot, PROTOCOL_VERSION,
    ServerEvent, ServerFrame, codec,
};
use tungstenite::client::IntoClientRequest;
use tungstenite::http::HeaderValue;
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Message, WebSocket};

use crate::daemon::Endpoint;

/// The app's own origin, which the daemon's allowlist accepts (`allowed_origins`).
const ORIGIN: &str = if cfg!(windows) {
    "http://tauri.localhost"
} else {
    "tauri://localhost"
};

/// How long one read waits before the caller gets a chance to stop.
const READ_TICK: Duration = Duration::from_millis(500);

pub struct Wire {
    ws: WebSocket<MaybeTlsStream<TcpStream>>,
    next_id: u64,
}

impl Wire {
    /// Connects and says `Hello`; the daemon answers with `Welcome` and a snapshot of the
    /// active project.
    pub fn connect(endpoint: &Endpoint, client: &str) -> Result<Wire, String> {
        let mut request = endpoint
            .url
            .as_str()
            .into_client_request()
            .map_err(|e| format!("bad endpoint: {e}"))?;
        request
            .headers_mut()
            .insert("Origin", HeaderValue::from_static(ORIGIN));
        let (mut ws, _) = tungstenite::connect(request)
            .map_err(|e| format!("could not reach the office service: {e}"))?;
        if let MaybeTlsStream::Plain(tcp) = ws.get_mut() {
            tcp.set_read_timeout(Some(READ_TICK))
                .map_err(|e| e.to_string())?;
            let _ = tcp.set_nodelay(true);
        }
        let mut wire = Wire { ws, next_id: 1 };
        wire.send(&ClientFrame::Hello {
            token: endpoint.token.clone(),
            client: client.to_owned(),
            protocol: PROTOCOL_VERSION,
            last_seen_seq: None,
            project_id: None,
            encoding: None,
        })?;
        Ok(wire)
    }

    fn send(&mut self, frame: &ClientFrame) -> Result<(), String> {
        let bytes = codec::to_msgpack(frame).map_err(|e| e.to_string())?;
        self.ws
            .send(Message::Binary(bytes.into()))
            .map_err(|e| format!("the office service went away: {e}"))
    }

    /// The next frame, or `None` when nothing arrived within one read tick.
    pub fn next(&mut self) -> Result<Option<ServerFrame>, String> {
        match self.ws.read() {
            Ok(Message::Binary(bytes)) => codec::from_msgpack(&bytes)
                .map(Some)
                .map_err(|e| e.to_string()),
            Ok(Message::Text(text)) => codec::from_json(text.as_str())
                .map(Some)
                .map_err(|e| e.to_string()),
            Ok(Message::Close(frame)) => Err(frame
                .map(|f| f.reason.to_string())
                .filter(|reason| !reason.is_empty())
                .unwrap_or_else(|| "the office service closed the connection".to_owned())),
            Ok(_) => Ok(None),
            Err(tungstenite::Error::Io(e))
                if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) =>
            {
                Ok(None)
            }
            Err(e) => Err(format!("the office service went away: {e}")),
        }
    }

    /// Reads until the snapshot that follows `Welcome`.
    pub fn snapshot(&mut self, timeout: Duration) -> Result<Box<OfficeSnapshot>, String> {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            let Some(frame) = self.next()? else { continue };
            for envelope in envelopes(frame) {
                if let ServerEvent::OfficeSnapshot { snapshot } = envelope.event {
                    return Ok(snapshot);
                }
            }
        }
        Err("the office service sent no snapshot".to_owned())
    }

    /// Sends one command and waits for its acknowledgement.
    pub fn command(
        &mut self,
        command: ClientCommand,
        timeout: Duration,
    ) -> Result<Option<CommandResult>, String> {
        let request_id = format!("shell-{}", self.next_id);
        self.next_id += 1;
        self.send(&ClientFrame::Command {
            request_id: request_id.clone(),
            command,
        })?;
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            let Some(frame) = self.next()? else { continue };
            for envelope in envelopes(frame) {
                if let ServerEvent::CommandAck {
                    request_id: id,
                    ok,
                    error,
                    result,
                } = envelope.event
                    && id == request_id
                {
                    return if ok {
                        Ok(result)
                    } else {
                        Err(error
                            .map(|e| e.message)
                            .unwrap_or_else(|| "the command failed".to_owned()))
                    };
                }
            }
        }
        Err("the office service did not answer in time".to_owned())
    }

    pub fn close(mut self) {
        let _ = self.ws.close(None);
        let _ = self.ws.flush();
    }
}

/// The envelopes one frame carries.
pub fn envelopes(frame: ServerFrame) -> Vec<Envelope> {
    match frame {
        ServerFrame::Envelope { envelope } => vec![envelope],
        ServerFrame::Batch { events } => events,
        _ => Vec::new(),
    }
}
