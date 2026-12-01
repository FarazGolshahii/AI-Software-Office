# ADR-0011: Loopback WebSocket for the worker

- Status: Accepted. Spike S2 confirmed it on Windows; macOS (WKWebView) still to confirm
- Date: 2026-11-30
- Refs: `technical_prd.md` §2, §7, §8.1; plan D10, §4.3; `docs/spikes.md` §S2; ADR-0027 (CSP)

## Context

The SharedWorker owns the daemon connection. Browsers cannot open Unix sockets or named pipes, and the Tauri JS API is not available inside web workers.

## Decision

- **Data channel:** the daemon serves `ws://127.0.0.1:<random port>/v1` on loopback only.
  - A per-launch token is written to `~/.virtual-office/run/endpoint.json`, readable by the user only.
  - The handshake is refused (403) unless `Origin` is one of the app's origins:
    - `http://tauri.localhost` (Windows);
    - `tauri://localhost` (macOS);
    - `http://localhost:1420` in dev builds only.
    A missing `Origin` is refused too.
  - The first frame must be `Hello{token}`; anything else closes the socket with code 4001.
  - Binary frames are MessagePack; JSON is a debug mode.
- **Control channel:** the Unix socket / named pipe carries health, version, shutdown and endpoint discovery. Non-browser clients (a future CLI, the mobile tunnel) use it, or a listener of their own, not the browser socket.

## Evidence (S2, Windows 11, WebView2 158, release build under the ADR-0027 CSP)

- The page runs at `http://tauri.localhost` in a secure context.
- A module SharedWorker starts from the app origin, and a second same-origin document attaches to the same worker.
- The worker's socket reaches the daemon with `Origin: http://tauri.localhost`.
- The right token is accepted; a wrong one is closed with 4001.
- Round trip page → worker → socket → daemon and back: 0.2 ms p50, 0.4 ms p95 (200 frames).
- A foreign `Origin` or no `Origin` gets 403. Other machines cannot connect.

## Consequences

The client CSP allows `connect-src ws://127.0.0.1:*` (ADR-0027). The same WebSocket protocol serves the future mobile companion through a TLS tunnel.

macOS still has to show that SharedWorker works in WKWebView from `tauri://localhost`, and that `ws://127.0.0.1` from that custom scheme is not blocked as mixed content. If either fails, use a dedicated Worker (plan P2.4), and as a last resort a Tauri-event bridge.
