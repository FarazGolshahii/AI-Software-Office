# ADR-0028: PixiJS renderer preference

- Status: Accepted for Windows (spike S1); re-measure on macOS
- Date: 2026-11-30
- Refs: plan P3 (office floor), ADR-0007; `docs/spikes.md` §S1

## Decision

The office floor initialises PixiJS v8 with `preference: 'webgl'` (WebGL2).

- WebGPU stays available behind a setting.
- The floor renders on demand, not on a ticker, so an idle office does not repaint.

## Evidence (release build, WebView2 158, Intel UHD 730, static 18 × 13 floor)

| | WebGPU | WebGL |
|---|---|---|
| `init` + first render | 575 ms | 64 ms |
| Webview tree at idle (private working set) | 168–177 MB | 185–188 MB |

## Consequences

- WebGL puts the floor on screen about half a second sooner, for about 10 MB more GPU-process memory. WebGPU support in WKWebView is newer, so macOS may tip the choice further.
- Revisit the choice if the full scene (P3.10: 8 agents walking, 60 FPS) runs better on WebGPU. The measurement setup is in `PixiProbe.tsx`.
