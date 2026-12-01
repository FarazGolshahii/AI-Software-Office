# ADR-0027: Client content security policy

- Status: Accepted for Windows (spikes S1, S2); recheck on macOS
- Date: 2026-11-30
- Refs: security spec; plan P2.1 (CSP was `null` in Phase 0); ADR-0011; `docs/spikes.md` §S1, §S2

## Decision

`tauri.conf.json` sets this policy (as a map, so Tauri can add its hashes):

```text
default-src 'self';
connect-src 'self' ipc: http://ipc.localhost ws://127.0.0.1:*;
worker-src 'self';
style-src 'self' 'unsafe-inline';
img-src 'self' data:;
font-src 'self'
```

- No `'unsafe-eval'` and no remote origins. The fonts are self-hosted (ADR-0016).
- Tauri adds `script-src 'self'` with hashes for its own injected scripts.
- `style-src 'unsafe-inline'` stays because Solid writes style attributes. Tauri does not add nonces to `style-src`, so the keyword stays effective.

## Evidence (release build, WebView2 158)

- Enforced: a fetch to a non-allowed address and an injected inline script were both blocked and reported.
- Under it: the Foundations screen, the SharedWorker transport (ADR-0011) and PixiJS 8.23 with both renderers ran with no violations.

## Consequences

- P2.1 adopts this policy instead of writing one.
- When Pixi starts loading textures it may use `blob:` workers for image decoding. Either add `worker-src blob:` then, or turn Pixi's workers off; decide with the first textures.
- A dev build also allows `http://localhost:1420` (Vite), and only there.
