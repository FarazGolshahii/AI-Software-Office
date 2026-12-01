// Phase 0 spike support (plan P0.3, spikes S1 and S2): records CSP violations and probe
// results on `window.__spike`, where a test harness reads them over the WebView2 DevTools
// protocol. Replaced by real telemetry in P2.1 (CSP) and P5 (startup measurements).

export interface SpikeRecord {
  csp: string[];
  [probe: string]: unknown;
}

declare global {
  interface Window {
    __spike: SpikeRecord;
  }
}

window.__spike = { csp: [] };

document.addEventListener('securitypolicyviolation', (event) => {
  window.__spike.csp.push(
    `${event.effectiveDirective} blocked ${event.blockedURI || 'inline'} (${event.sourceFile || 'document'}:${event.lineNumber})`,
  );
});

export function record(probe: string, value: unknown): void {
  window.__spike[probe] = value;
}
