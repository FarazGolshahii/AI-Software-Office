# ADR-0015: How client memory and start-up are measured

- Status: Accepted for Windows (spike S1); macOS numbers still to take
- Date: 2026-11-30
- Refs: QA plan §2 ("`desktop-client` idle RSS ≤ 50 MB", "cold launch to interactive ≤ 650 ms"); plan D14; `docs/spikes.md` §S1

## Context

WebView2 (Windows) and WKWebView (macOS) render in separate processes. The client's own process is small, but the whole tree is not, so the SLA rows need a defined method before they can gate a release.

## Decision

**Memory.** `spikes/scripts/s1-measure.ps1` is the reference method on Windows; P5 turns it into the CI benchmark. It samples 10 s after start, on a release build with no dev server.

- **"Client idle RSS ≤ 50 MB" gates on the client process's working set** (`desktop-client.exe`; on macOS the app process's RSS).
- The whole tree (client and all webview processes) is a **separate, tracked budget**, measured as the sum of the processes' private working sets (Task Manager's "Memory"). Its idle budget with the office floor drawn is **≤ 200 MB, warning at 250 MB**. It does not gate a release until it has numbers from both operating systems.
- "Combined peak" in the QA table is daemon + client process. The webview tree is reported next to it.

**Start-up.** "Cold launch to interactive" is the time from the process's creation to the page's `app-mounted` performance mark (`performance.timeOrigin + mark`). It is read over the DevTools protocol from a build that has `additionalBrowserArgs` with `--remote-debugging-port` (spike-only config). Each run reports both the first launch after the webview processes are gone and relaunches.

## Evidence (S1, Windows 11, WebView2 158, release build)

| | Measured |
|---|---|
| Client process at idle | 28.6–29.0 MB working set (3.9–4.1 MB private working set): **passes** |
| Tree at idle, no canvas | 104–129 MB private working set |
| Tree at idle with the Pixi floor | 168–188 MB private working set |
| Launch → `app-mounted` | Bimodal over 24 launches: 0.50–0.71 s (17 launches, median 0.56 s) or 2.27–2.46 s (7 launches) |

## Consequences

- No system webview can bring its whole tree under 50 MB. The gate on the client process is the only reading of the row that can pass. This was checked against the numbers rather than assumed.
- Start-up passes when warm and fails in the slow mode, and the slow mode is inside WebView2's start. P2.1 paints the window in the canvas colour at once (the window exists after about 50 ms). P5 finds the slow mode on a clean Windows 11 VM before the gate is enforced.
- macOS repeats this with WKWebView in Phase 2, on a Mac or a macOS CI runner with a GUI session.
