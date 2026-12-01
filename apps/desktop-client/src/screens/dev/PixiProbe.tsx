import { createSignal, onCleanup, onMount } from 'solid-js';
import { record } from './diagnostics';
import './Probes.css';

// Spike S1 (plan P0.3): which renderer PixiJS v8 picks in this webview, how long `init`
// takes, and what a static floor costs at idle. Draws the 18 × 13 floor with the design's
// projection P(x, y, z) = [OX + (x − y)·36, OY + (x + y)·18 − z] and renders once: no ticker,
// so an idle floor does not repaint.
//
// Query options on the hash: `renderer=webgpu|webgl` (default webgpu), `unsafeEval=1` to
// load Pixi's no-eval shims first (for a CSP without 'unsafe-eval').

const OX = 510;
const OY = 168;
const project = (x: number, y: number, z = 0): [number, number] => [
  OX + (x - y) * 36,
  OY + (x + y) * 18 - z,
];

interface GpuAdapterInfo {
  vendor?: string;
  architecture?: string;
  description?: string;
}
interface GpuLike {
  requestAdapter(): Promise<{ info?: GpuAdapterInfo } | null>;
}

export default function PixiProbe() {
  let host!: HTMLDivElement;
  const [status, setStatus] = createSignal('starting');
  let destroy = () => {};

  onMount(async () => {
    const params = new URLSearchParams(location.hash.split('?')[1] ?? '');
    const preference = params.get('renderer') === 'webgl' ? 'webgl' : 'webgpu';
    const started = performance.now();
    try {
      if (params.get('unsafeEval') === '1') await import('pixi.js/unsafe-eval');
      const { Application, Graphics } = await import('pixi.js');
      const imported = performance.now();
      const app = new Application();
      await app.init({
        preference,
        resizeTo: host,
        antialias: true,
        autoStart: false,
        backgroundAlpha: 0,
      });
      host.appendChild(app.canvas);
      const floor = new Graphics();
      for (let x = 0; x < 18; x++) {
        for (let y = 0; y < 13; y++) {
          const corners = [project(x, y), project(x + 1, y), project(x + 1, y + 1), project(x, y + 1)];
          floor
            .poly(corners.flat())
            .fill((x + y) % 2 ? 0xe9e6dd : 0xf1eee7)
            .stroke({ width: 1, color: 0xd9d5ca });
        }
      }
      app.stage.addChild(floor);
      app.render();
      const rendered = performance.now();
      const gpu = (navigator as Navigator & { gpu?: GpuLike }).gpu;
      const adapter = gpu ? await gpu.requestAdapter() : null;
      const info = adapter?.info;
      const result = {
        requested: preference,
        renderer: app.renderer.name,
        importMs: Math.round(imported - started),
        initAndFirstRenderMs: Math.round(rendered - imported),
        webgpuApi: Boolean(gpu),
        webgpuAdapter: info
          ? { vendor: info.vendor, architecture: info.architecture, description: info.description }
          : null,
        webgl2: Boolean(document.createElement('canvas').getContext('webgl2')),
      };
      record('pixi', result);
      setStatus(JSON.stringify(result, null, 2));
      destroy = () => app.destroy(true);
    } catch (error) {
      record('pixi', { requested: preference, error: String(error) });
      setStatus(`error: ${String(error)}`);
    }
  });
  onCleanup(() => destroy());

  return (
    <div class="pixi-probe">
      <div ref={host} class="pixi-probe__canvas" />
      <pre class="pixi-probe__status mono">{status()}</pre>
    </div>
  );
}
