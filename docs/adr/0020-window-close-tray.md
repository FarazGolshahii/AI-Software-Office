# ADR-0020: Closing the window keeps a tray process

- Status: Proposed (default applied; owner question 3 in plan §8)
- Date: 2026-11-30
- Refs: `technical_prd.md` §1.2 (background persistence), §3 (tray icon); design `Settings` ("Keep working after I close the window … you get a notification"); plan D19

## Context

Closing the window must leave the daemon running. Someone still has to show a notification when an agent needs the CEO.

## Decision

Closing the window destroys the webview, which frees its memory. A small tray process (no webview) stays to relay notifications and to reopen the office. "Quit" in the tray exits the client; "Quit service" stops the daemon.

## Consequences

No webview memory while the window is closed, and notifications keep working.
