//! S2: the daemon's loopback WebSocket, reduced to what the transport spike needs
//! (ADR-0011): bind 127.0.0.1, check the `Origin` header against the app's origins,
//! require `{"type":"hello","token":…}` as the first frame, then echo every frame.
//!
//! Usage: `s2-ws-echo [port] [token]` (defaults 47823, `spike-token`). Logs one line per
//! connection with the Origin it saw, so a run shows what each webview sends.

use std::time::Instant;

use anyhow::Result;
use futures_util::{SinkExt, StreamExt};
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tokio_tungstenite::tungstenite::http::StatusCode;
use tokio_tungstenite::tungstenite::protocol::CloseFrame;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;

/// Origins the app is served from: Windows (WebView2), macOS (WKWebView), and the Vite dev server.
const ALLOWED_ORIGINS: &[&str] = &[
    "http://tauri.localhost",
    "https://tauri.localhost",
    "tauri://localhost",
    "http://localhost:1420",
];

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let port: u16 = std::env::args()
        .nth(1)
        .and_then(|p| p.parse().ok())
        .unwrap_or(47823);
    let token = std::env::args()
        .nth(2)
        .unwrap_or_else(|| "spike-token".into());
    let listener = TcpListener::bind(("127.0.0.1", port)).await?;
    println!("listening on ws://127.0.0.1:{port}/v1");
    let started = Instant::now();
    loop {
        let (stream, peer) = listener.accept().await?;
        let token = token.clone();
        tokio::spawn(async move {
            let mut origin = String::from("(none)");
            let mut path = String::new();
            let handshake =
                tokio_tungstenite::accept_hdr_async(stream, |req: &Request, resp: Response| {
                    origin = req
                        .headers()
                        .get("origin")
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or("(none)")
                        .to_owned();
                    path = req.uri().to_string();
                    if ALLOWED_ORIGINS.contains(&origin.as_str()) {
                        Ok(resp)
                    } else {
                        let mut refusal = ErrorResponse::new(Some("origin not allowed".into()));
                        *refusal.status_mut() = StatusCode::FORBIDDEN;
                        Err(refusal)
                    }
                })
                .await;
            let t = started.elapsed().as_secs_f64();
            let mut ws = match handshake {
                Ok(ws) => {
                    println!("[{t:7.2}s] {peer} {path} origin={origin}: accepted");
                    ws
                }
                Err(e) => {
                    println!("[{t:7.2}s] {peer} {path} origin={origin}: refused ({e})");
                    return;
                }
            };
            // First frame must be the hello with the per-launch token.
            let hello_ok = match ws.next().await {
                Some(Ok(Message::Text(text))) => {
                    text.contains("\"hello\"") && text.contains(&format!("\"{token}\""))
                }
                _ => false,
            };
            if !hello_ok {
                println!("           {peer}: bad or missing hello, closing with 4001");
                let frame = CloseFrame {
                    code: CloseCode::from(4001),
                    reason: "unauthorized".into(),
                };
                let _ = ws.send(Message::Close(Some(frame))).await;
                return;
            }
            let _ = ws.send(Message::text(r#"{"type":"welcome"}"#)).await;
            let mut frames = 0u64;
            while let Some(Ok(message)) = ws.next().await {
                match message {
                    Message::Text(_) | Message::Binary(_) => {
                        frames += 1;
                        if ws.send(message).await.is_err() {
                            break;
                        }
                    }
                    Message::Close(_) => break,
                    _ => {}
                }
            }
            println!("           {peer}: closed after echoing {frames} frames");
        });
    }
}
