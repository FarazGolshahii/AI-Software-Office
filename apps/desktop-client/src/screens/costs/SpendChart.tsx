// "Spend so far, against the cap" (Budget artboard): the cumulative ledger as an area chart with
// the warning and cap lines, violet stretches where a gate held the project, and a crosshair you
// can move with the mouse or the arrow keys. The reading is announced politely.

import { createMemo, createSignal, For, Show } from 'solid-js';
import { clock, money } from '../../lib/format';
import { capLabel, moneyAxis, timeTicks, type GateSpan, type SpendPoint } from './model';

const W = 640;
const H = 220;
const LEFT = 44;
const RIGHT = 628;
const TOP = 16;
const BOTTOM = 196;

export function SpendChart(props: { points: readonly SpendPoint[]; limit: number; warnAt: number; gates: readonly GateSpan[]; label: string }) {
  const start = () => props.points[0]?.t ?? 0;
  const end = () => props.points[props.points.length - 1]?.t ?? 1;
  const axis = createMemo(() => moneyAxis(Math.max(props.limit, ...props.points.map((p) => p.v))));
  const X = (t: number) => LEFT + ((t - start()) / Math.max(1, end() - start())) * (RIGHT - LEFT);
  const Y = (v: number) => BOTTOM - (v / axis().max) * (BOTTOM - TOP);
  const pctX = (x: number) => `${((x / W) * 100).toFixed(2)}%`;
  const pctY = (y: number) => `${((y / H) * 100).toFixed(2)}%`;

  // A step line: spend jumps when a call is priced and stays flat in between.
  const line = createMemo(() => {
    const pts = props.points;
    if (!pts.length) return '';
    let d = `M${X(pts[0].t).toFixed(1)} ${Y(pts[0].v).toFixed(1)}`;
    for (let i = 1; i < pts.length; i++) {
      d += ` L${X(pts[i].t).toFixed(1)} ${Y(pts[i - 1].v).toFixed(1)} L${X(pts[i].t).toFixed(1)} ${Y(pts[i].v).toFixed(1)}`;
    }
    return d;
  });
  const area = createMemo(() => {
    const pts = props.points;
    if (!pts.length) return '';
    return `${line()} L${X(pts[pts.length - 1].t).toFixed(1)} ${BOTTOM} L${X(pts[0].t).toFixed(1)} ${BOTTOM} Z`;
  });
  const grid = createMemo(() => {
    const out: { v: number; y: number }[] = [];
    const { max, step } = axis();
    for (let i = 0; i * step <= max + 1e-9; i++) {
      const v = Math.round(i * step * 100) / 100;
      out.push({ v, y: Y(v) });
    }
    return out;
  });
  const ticks = createMemo(() => timeTicks(start(), end()).map((t) => ({ ...t, x: X(t.t) })));

  const [hover, setHover] = createSignal<number | null>(null);
  const index = () => {
    const h = hover();
    return h === null ? props.points.length - 1 : Math.max(0, Math.min(props.points.length - 1, h));
  };
  const point = () => props.points[index()];
  let box!: HTMLDivElement;
  const nearest = (clientX: number) => {
    const r = box.getBoundingClientRect();
    const x = ((clientX - r.left) / r.width) * W;
    let best = 0;
    let gap = Infinity;
    props.points.forEach((p, i) => {
      const g = Math.abs(X(p.t) - x);
      if (g < gap) {
        gap = g;
        best = i;
      }
    });
    return best;
  };

  return (
    <div
      ref={box}
      class="spend-chart"
      tabIndex={0}
      aria-label={`${props.label} Use the arrow keys to read the spend at each step.`}
      onMouseMove={(e) => setHover(nearest(e.clientX))}
      onMouseLeave={() => setHover(null)}
      onBlur={() => setHover(null)}
      onKeyDown={(e) => {
        const n = props.points.length;
        if (!n) return;
        const i = index();
        const next = e.key === 'ArrowLeft' ? i - 1 : e.key === 'ArrowRight' ? i + 1 : e.key === 'Home' ? 0 : e.key === 'End' ? n - 1 : null;
        if (next === null) return;
        e.preventDefault();
        setHover(Math.max(0, Math.min(n - 1, next)));
      }}
    >
      <svg viewBox={`0 0 ${W} ${H}`} preserveAspectRatio="none" role="img" aria-label={props.label} class="spend-chart__svg">
        <For each={grid().filter((g) => g.v > 0)}>
          {(g) => <path d={`M${LEFT} ${g.y.toFixed(1)}H${RIGHT}`} class="spend-chart__grid" vector-effect="non-scaling-stroke" />}
        </For>
        <path d={`M${LEFT} ${BOTTOM}H${RIGHT}`} class="spend-chart__grid" vector-effect="non-scaling-stroke" />
        <For each={props.gates}>
          {(g) => (
            <rect
              x={X(Math.max(g.from, start())).toFixed(1)}
              y={TOP}
              width={Math.max(2, X(Math.min(g.to, end())) - X(Math.max(g.from, start()))).toFixed(1)}
              height={BOTTOM - TOP}
              class="spend-chart__gate"
            />
          )}
        </For>
        <Show when={props.warnAt > 0}>
          <path d={`M${LEFT} ${Y(props.warnAt).toFixed(1)}H${RIGHT}`} class="spend-chart__warn" vector-effect="non-scaling-stroke" />
        </Show>
        <Show when={props.limit > 0}>
          <path d={`M${LEFT} ${Y(props.limit).toFixed(1)}H${RIGHT}`} class="spend-chart__cap" vector-effect="non-scaling-stroke" />
        </Show>
        <path d={area()} class="spend-chart__area" />
        <path d={line()} class="spend-chart__line" vector-effect="non-scaling-stroke" />
        <Show when={point()}>
          {(p) => <path d={`M${X(p().t).toFixed(1)} ${TOP}V${BOTTOM}`} class="spend-chart__cross" vector-effect="non-scaling-stroke" />}
        </Show>
      </svg>
      <For each={grid()}>
        {(g) => (
          <span class="spend-chart__y" aria-hidden="true" style={{ top: pctY(g.y) }}>
            ${Number.isInteger(g.v) ? g.v : g.v.toFixed(2)}
          </span>
        )}
      </For>
      <For each={ticks()}>
        {(t) => (
          <span class="spend-chart__x" aria-hidden="true" style={{ left: pctX(t.x) }}>
            {t.label}
          </span>
        )}
      </For>
      <Show when={props.warnAt > 0 && props.warnAt < axis().max}>
        <span class="spend-chart__mark spend-chart__mark--warn" aria-hidden="true" style={{ top: `calc(${pctY(Y(props.warnAt))} - 18px)` }}>
          Warning · {money(props.warnAt)}
        </span>
      </Show>
      <Show when={props.limit > 0}>
        <span class="spend-chart__mark spend-chart__mark--cap" aria-hidden="true" style={{ top: `calc(${pctY(Y(props.limit))} - 18px)` }}>
          {capLabel(props.limit)}
        </span>
      </Show>
      <For each={props.gates}>
        {(g) => (
          <span
            class="spend-chart__gate-label"
            aria-hidden="true"
            title={g.title}
            style={{ left: pctX((X(Math.max(g.from, start())) + X(Math.min(g.to, end()))) / 2) }}
          >
            Gate
          </span>
        )}
      </For>
      <Show when={point()}>
        {(p) => (
          <>
            <span class="spend-chart__dot" aria-hidden="true" style={{ left: pctX(X(p().t)), top: pctY(Y(p().v)) }} />
            <div class="spend-chart__tip" aria-live="polite" style={{ left: pctX(X(p().t)), top: pctY(Y(p().v)) }} data-edge={X(p().t) > 520 ? 'right' : X(p().t) < 120 ? 'left' : undefined}>
              <span class="num-mono">{clock(p().t)}</span> · <strong>{money(p().v)}</strong> spent
            </div>
          </>
        )}
      </Show>
    </div>
  );
}
