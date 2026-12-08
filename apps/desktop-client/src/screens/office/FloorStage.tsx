// The office floor as a state-driven isometric SVG (plan P2.8). Phase 3 swaps this for the
// PixiJS scene; until then every desk, person, halo, board count, rack LED, walk and consult is
// drawn from the live office state with the Office-Iso projection and palette.

import { createMemo, createSignal, For, onCleanup, Show, type JSX } from 'solid-js';
import type { OfficeData, WalkInfo } from '../../data/state';
import { initial } from '../../lib/format';
import type { Agent, DeskSlot, FloorPoint, Furniture, Hotspot } from '../../protocol';
import { agentActivity, boardColumn, isScrumMaster, shortRole, stateLabel, tintInk, visibleState } from '../../stores/selectors';
import type { VisibleState } from '../../design/status';

const OX = 510;
const OY = 168;
const TW = 36;
const TH = 18;
const WALL = 150;

type Pt = [number, number];

export function project(x: number, y: number, z = 0): Pt {
  return [OX + (x - y) * TW, OY + (x + y) * TH - z];
}

function pts(list: Pt[]): string {
  return list.map((p) => `${p[0].toFixed(1)},${p[1].toFixed(1)}`).join(' ');
}

interface Palette {
  floor: string;
  grid: string;
  slabL: string;
  slabR: string;
  wallR: string;
  wallL: string;
  cap: string;
  base: string;
  frame: string;
  sky1: string;
  sky2: string;
  lit: string;
  deskTop: string;
  deskL: string;
  deskR: string;
  mon: string;
  monS: string;
  chair: string;
  paper: string;
  paperS: string;
  ceoFloor: string;
  glassF: string;
  glassS: string;
  woodT: string;
  woodL: string;
  woodR: string;
  books: string[];
  pot: string;
  leaf: string;
  sofa: string;
  sofaT: string;
  lampPole: string;
  lampShade: string;
  rackT: string;
  rackL: string;
  rackR: string;
  board: string;
  boardF: string;
  dash: string;
  glow: number;
  halo: number;
  path: string;
  cards: string[];
}

const DAY: Palette = {
  floor: '#ECE6DA',
  grid: 'rgba(23,24,28,0.035)',
  slabL: '#D7CEBD',
  slabR: '#C8BEAB',
  wallR: '#F8F5EF',
  wallL: '#EEE9DF',
  cap: '#DCD4C5',
  base: '#D3CAB9',
  frame: '#CFC8BB',
  sky1: '#BCD7F1',
  sky2: '#EAF3FB',
  lit: '#F2C45A',
  deskTop: '#FFFFFF',
  deskL: '#ECE7DD',
  deskR: '#DDD6C8',
  mon: '#2B2E36',
  monS: '#3B3F49',
  chair: '#3E4452',
  paper: '#FFFFFF',
  paperS: '#E2DCCF',
  ceoFloor: 'rgba(150,110,60,0.10)',
  glassF: 'rgba(150,190,235,0.16)',
  glassS: 'rgba(100,140,195,0.55)',
  woodT: '#D8B68C',
  woodL: '#C79F72',
  woodR: '#B48C62',
  books: ['#C9B79A', '#A9B8C9', '#B9A3B0', '#A9BFAE', '#D9A07A'],
  pot: '#DDD3C2',
  leaf: '#5FA273',
  sofa: '#C9765A',
  sofaT: '#D98A6E',
  lampPole: '#4A4C55',
  lampShade: '#F3EBDD',
  rackT: '#454B58',
  rackL: '#363B46',
  rackR: '#2C3039',
  board: '#FFFFFF',
  boardF: '#CFC8BB',
  dash: '#A8A397',
  glow: 0.22,
  halo: 0.14,
  path: '#2F55D4',
  cards: ['#F1EFEA', '#F1EFEA', '#FFF1CC', '#E3E9FC', '#FBDADA', '#DDF1E4'],
};

const NIGHT: Palette = {
  floor: '#222735',
  grid: 'rgba(255,255,255,0.03)',
  slabL: '#161A23',
  slabR: '#11141B',
  wallR: '#2A3041',
  wallL: '#242A39',
  cap: '#353C4F',
  base: '#1D2230',
  frame: '#3C4459',
  sky1: '#09122B',
  sky2: '#1B2B57',
  lit: '#F2C45A',
  deskTop: '#3A4153',
  deskL: '#2C3241',
  deskR: '#252A37',
  mon: '#0B0D12',
  monS: '#191C24',
  chair: '#12151B',
  paper: '#C9CED8',
  paperS: '#9EA4B1',
  ceoFloor: 'rgba(120,150,230,0.07)',
  glassF: 'rgba(110,150,230,0.10)',
  glassS: 'rgba(140,175,240,0.45)',
  woodT: '#5E4A3A',
  woodL: '#4D3C2F',
  woodR: '#403226',
  books: ['#7A6A52', '#56657A', '#6B5864', '#5B6E5E', '#8A5E44'],
  pot: '#333947',
  leaf: '#3E7A55',
  sofa: '#7A4636',
  sofaT: '#8C5242',
  lampPole: '#4A5163',
  lampShade: '#E9D9B5',
  rackT: '#1C1F27',
  rackL: '#15181E',
  rackR: '#101217',
  board: '#1C2130',
  boardF: '#3C4459',
  dash: '#4A5163',
  glow: 0.55,
  halo: 0.22,
  path: '#8EA2FF',
  cards: ['#2B303D', '#2B303D', '#4A3B12', '#24305E', '#4A2023', '#1B3A28'],
};

/** State ring and screen colours (Office-Iso `ST`). */
const STATE_COL: Record<VisibleState, { ring: string; scr: string }> = {
  idle: { ring: '#2E9B55', scr: '#3FBF6E' },
  working: { ring: '#E3A008', scr: '#F2B533' },
  waiting: { ring: '#EE6A1F', scr: '#FF8A47' },
  error: { ring: '#D63030', scr: '#F25555' },
  paused: { ring: '#8B9099', scr: '#3A3D45' },
};

/** A saturated shirt colour from the identity tint (Office-Iso: "a saturated version of the tint"). */
export function shirtColour(tint: string): string {
  const m = /^#?([0-9a-f]{6})$/i.exec(tint.trim());
  if (!m) return '#6F8FE6';
  const n = parseInt(m[1], 16);
  let r = ((n >> 16) & 255) / 255;
  let g = ((n >> 8) & 255) / 255;
  let b = (n & 255) / 255;
  const max = Math.max(r, g, b);
  const min = Math.min(r, g, b);
  let h = 0;
  let s = 0;
  let l = (max + min) / 2;
  if (max !== min) {
    const d = max - min;
    s = l > 0.5 ? d / (2 - max - min) : d / (max + min);
    h = max === r ? (g - b) / d + (g < b ? 6 : 0) : max === g ? (b - r) / d + 2 : (r - g) / d + 4;
    h /= 6;
  }
  s = Math.min(0.62, s * 1.6 + 0.18);
  l = Math.min(0.62, Math.max(0.3, l * 0.68));
  const q = l < 0.5 ? l * (1 + s) : l + s - l * s;
  const p = 2 * l - q;
  const hue = (t: number) => {
    let x = t;
    if (x < 0) x += 1;
    if (x > 1) x -= 1;
    if (x < 1 / 6) return p + (q - p) * 6 * x;
    if (x < 1 / 2) return q;
    if (x < 2 / 3) return p + (q - p) * (2 / 3 - x) * 6;
    return p;
  };
  r = hue(h + 1 / 3);
  g = hue(h);
  b = hue(h - 1 / 3);
  const hex = (v: number) => Math.round(v * 255).toString(16).padStart(2, '0');
  return `#${hex(r)}${hex(g)}${hex(b)}`;
}

const SKIN = ['#F2C9A9', '#C48A62', '#F4CFB4', '#E7B98F', '#DFAB84', '#9A6443', '#F0C5A3', '#7A4B2E', '#D8A17C'];
const HAIR = ['#6B4226', '#1E1916', '#C9A36A', '#8A5A2B', '#17171B', '#121214', '#2B2118', '#191313', '#3A281C'];

function hashOf(s: string): number {
  let h = 0;
  for (let i = 0; i < s.length; i++) h = (h * 31 + s.charCodeAt(i)) | 0;
  return Math.abs(h);
}

/** An iso box: top and the two visible faces. */
function Box(props: { x: number; y: number; w: number; d: number; z0?: number; z1: number; top: string; left: string; right: string; stroke?: string; opacity?: number }) {
  const z0 = () => props.z0 ?? 0;
  return (
    <g opacity={props.opacity ?? 1}>
      <polygon
        points={pts([project(props.x, props.y + props.d, props.z1), project(props.x + props.w, props.y + props.d, props.z1), project(props.x + props.w, props.y + props.d, z0()), project(props.x, props.y + props.d, z0())])}
        fill={props.left}
      />
      <polygon
        points={pts([project(props.x + props.w, props.y, props.z1), project(props.x + props.w, props.y + props.d, props.z1), project(props.x + props.w, props.y + props.d, z0()), project(props.x + props.w, props.y, z0())])}
        fill={props.right}
      />
      <polygon
        points={pts([project(props.x, props.y, props.z1), project(props.x + props.w, props.y, props.z1), project(props.x + props.w, props.y + props.d, props.z1), project(props.x, props.y + props.d, props.z1)])}
        fill={props.top}
        stroke={props.stroke}
        stroke-width={props.stroke ? 1 : 0}
      />
    </g>
  );
}

export interface FloorStageProps {
  data: OfficeData;
  night: boolean;
  now: number;
  zoom: number;
  selectedId: string | null;
  onPick: (agentId: string) => void;
  onHire: (slotId: string) => void;
  onHotspot: (h: Hotspot) => void;
}

interface Seat {
  slot: DeskSlot;
  agent: Agent | undefined;
}

/** Points where an agent is drawn: seated, or standing at the board for the Scrum Master. */
function agentSpot(d: OfficeData, a: Agent): FloorPoint {
  if (isScrumMaster(a)) return d.layout.board_station;
  const slot = d.layout.desk_slots.find((s) => s.agent_id === a.id || s.id === a.desk_slot);
  return slot ? slot.seat : { x: a.desk_x + 1, y: a.desk_y + 1.55 };
}

export function FloorStage(props: FloorStageProps) {
  const C = () => (props.night ? NIGHT : DAY);
  const L = () => props.data.layout;
  const w = () => Math.max(L().tiles_w, 18);
  const h = () => Math.max(L().tiles_h, 13);

  const view = createMemo(() => {
    const left = project(0, h())[0] - 30;
    const right = project(w(), 0)[0] + 30;
    const top = project(0, 0, WALL + 14)[1] - 18;
    const bottom = project(w(), h())[1] + 16 + 30;
    return { x: left, y: top, w: right - left, h: bottom - top };
  });

  const seats = createMemo<Seat[]>(() =>
    [...L().desk_slots]
      .sort((a, b) => a.x + a.y - (b.x + b.y))
      .map((slot) => ({ slot, agent: slot.agent_id ? props.data.agents[slot.agent_id] : undefined })),
  );
  const agents = createMemo(() => Object.values(props.data.agents).filter((a) => !a.dismissed_at));
  const boardCounts = createMemo(() => {
    const cols: Record<string, number> = { backlog: 0, ready: 0, in_progress: 0, in_review: 0, blocked: 0, done: 0 };
    for (const t of Object.values(props.data.tasks)) if (t.kind === 'WORK') cols[boardColumn(t)] += 1;
    return [cols.backlog, cols.ready, cols.in_progress, cols.in_review, cols.blocked, cols.done];
  });
  const queueDepth = (agentId: string) =>
    Object.values(props.data.tasks).filter(
      (t) => t.assigned_agent_id === agentId && t.status !== 'DONE' && t.id !== props.data.agents[agentId]?.current_task_id,
    ).length;

  // Walk animation clock: rAF only while someone is walking.
  const [tick, setTick] = createSignal(Date.now());
  let raf = 0;
  const loop = () => {
    setTick(Date.now());
    raf = props.data.walks.length ? requestAnimationFrame(loop) : 0;
  };
  const walks = createMemo(() => {
    const list = props.data.walks;
    if (list.length && !raf) raf = requestAnimationFrame(loop);
    return list;
  });
  onCleanup(() => raf && cancelAnimationFrame(raf));

  const walkPos = (wk: WalkInfo): FloorPoint & { arrived: boolean } => {
    const t = tick();
    const total = Math.max(1, wk.until - wk.startedAt);
    const half = total / 2;
    const k = Math.min(1, Math.max(0, (t - wk.startedAt) / half));
    // There and back: out for the first half, home for the second.
    const f = k < 1 ? k : Math.max(0, 1 - (t - wk.startedAt - half) / half);
    return { x: wk.from.x + (wk.to.x - wk.from.x) * f, y: wk.from.y + (wk.to.y - wk.from.y) * f, arrived: k >= 1 };
  };
  const walking = (agentId: string) => walks().find((wk) => wk.agentId === agentId);

  const openConsults = createMemo(() => Object.values(props.data.consults).filter((c) => !c.answer));

  // Overlay positions in percent of the viewBox.
  const pct = (p: Pt) => ({ left: `${((p[0] - view().x) / view().w) * 100}%`, top: `${((p[1] - view().y) / view().h) * 100}%` });

  const furniture = (kind: Furniture['kind']) => L().furniture.filter((f) => f.kind === kind);
  const tagMode = () => (props.zoom < 0.5 ? 'dot' : props.zoom < 0.75 ? 'token' : 'tag');

  return (
    <div class="floor" style={{ 'aspect-ratio': `${view().w} / ${view().h}` }}>
      <svg
        class="floor__svg"
        viewBox={`${view().x} ${view().y} ${view().w} ${view().h}`}
        role="img"
        aria-label={`Office floor with ${agents().length} people at ${L().desk_slots.length} desks`}
      >
        <defs>
          <linearGradient id="floor-sky" x1="0" y1="0" x2="0" y2="1">
            <stop offset="0" stop-color={C().sky1} />
            <stop offset="1" stop-color={C().sky2} />
          </linearGradient>
        </defs>

        {/* Slab and floor */}
        <polygon points={pts([project(0, h()), project(w(), h()), project(w(), h(), -16), project(0, h(), -16)])} fill={C().slabL} />
        <polygon points={pts([project(w(), 0), project(w(), h()), project(w(), h(), -16), project(w(), 0, -16)])} fill={C().slabR} />
        <polygon points={pts([project(0, 0), project(w(), 0), project(w(), h()), project(0, h())])} fill={C().floor} />
        <g stroke={C().grid} stroke-width="1">
          <For each={Array.from({ length: w() - 1 }, (_, i) => i + 1)}>
            {(x) => <line x1={project(x, 0)[0]} y1={project(x, 0)[1]} x2={project(x, h())[0]} y2={project(x, h())[1]} />}
          </For>
          <For each={Array.from({ length: h() - 1 }, (_, i) => i + 1)}>
            {(y) => <line x1={project(0, y)[0]} y1={project(0, y)[1]} x2={project(w(), y)[0]} y2={project(w(), y)[1]} />}
          </For>
        </g>

        {/* Back walls */}
        <polygon points={pts([project(0, 0, 0), project(0, h(), 0), project(0, h(), WALL), project(0, 0, WALL)])} fill={C().wallL} />
        <polygon points={pts([project(0, 0, 0), project(w(), 0, 0), project(w(), 0, WALL), project(0, 0, WALL)])} fill={C().wallR} />
        <polygon points={pts([project(0, 0, 0), project(0, h(), 0), project(0, h(), 8), project(0, 0, 8)])} fill={C().base} />
        <polygon points={pts([project(0, 0, 0), project(w(), 0, 0), project(w(), 0, 8), project(0, 0, 8)])} fill={C().base} />
        <polyline points={pts([project(0, h(), WALL), project(0, 0, WALL), project(w(), 0, WALL)])} fill="none" stroke={C().cap} stroke-width="5" stroke-linejoin="round" />

        {/* Windows on the y = 0 wall */}
        <For each={furniture('WINDOW')}>
          {(f) => (
            <g>
              <polygon points={pts([project(f.x, 0, 48), project(f.x + f.w, 0, 48), project(f.x + f.w, 0, 132), project(f.x, 0, 132)])} fill="url(#floor-sky)" stroke={C().frame} stroke-width="3" />
              <Show when={props.night}>
                <For each={[0.2, 0.45, 0.7]}>
                  {(k) => <circle cx={project(f.x + f.w * k, 0, 70)[0]} cy={project(f.x + f.w * k, 0, 70)[1]} r="2" fill={C().lit} opacity="0.85" />}
                </For>
              </Show>
            </g>
          )}
        </For>

        {/* Zones: CEO office wash, library rug */}
        <For each={L().zones.filter((z) => z.kind === 'CEO_OFFICE' || z.kind === 'LIBRARY')}>
          {(z) => (
            <polygon
              points={pts([project(z.x, z.y), project(z.x + z.w, z.y), project(z.x + z.w, z.y + z.h), project(z.x, z.y + z.h)])}
              fill={z.kind === 'CEO_OFFICE' ? C().ceoFloor : 'rgba(120,96,60,0.07)'}
            />
          )}
        </For>

        {/* Sprint board on the left wall, mirroring the real column counts */}
        <For each={furniture('SPRINT_BOARD')}>
          {(f) => {
            const y0 = f.y;
            const y1 = f.y + Math.max(f.h, 3.6);
            const colW = (y1 - y0 - 0.3) / 6;
            const heads = ['#8B9099', '#2F55D4', '#E3A008', '#7445D6', '#D63030', '#2E9B55'];
            return (
              <g>
                <polygon points={pts([project(0.02, y0, 50), project(0.02, y1, 50), project(0.02, y1, 128), project(0.02, y0, 128)])} fill={C().board} stroke={C().boardF} stroke-width="3" />
                <For each={boardCounts()}>
                  {(n, i) => {
                    const cy0 = y0 + 0.15 + i() * colW;
                    return (
                      <g>
                        <polygon points={pts([project(0.03, cy0 + 0.05, 118), project(0.03, cy0 + colW - 0.05, 118), project(0.03, cy0 + colW - 0.05, 123), project(0.03, cy0 + 0.05, 123)])} fill={heads[i()]} />
                        <For each={Array.from({ length: Math.min(5, n) }, (_, k) => k)}>
                          {(k) => (
                            <polygon
                              points={pts([project(0.03, cy0 + 0.1, 110 - k * 11), project(0.03, cy0 + colW - 0.1, 110 - k * 11), project(0.03, cy0 + colW - 0.1, 102 - k * 11), project(0.03, cy0 + 0.1, 102 - k * 11)])}
                              fill={C().cards[i()]}
                              stroke={C().boardF}
                              stroke-width="0.6"
                            />
                          )}
                        </For>
                      </g>
                    );
                  }}
                </For>
              </g>
            );
          }}
        </For>

        {/* Sandbox racks: LEDs blink amber while a runner is busy */}
        <For each={furniture('RACK')}>
          {(f, i) => (
            <g>
              <Box x={f.x} y={f.y} w={Math.max(0.7, f.w)} d={Math.max(0.9, f.h)} z1={96} top={C().rackT} left={C().rackL} right={C().rackR} />
              <For each={Array.from({ length: 6 }, (_, r) => r)}>
                {(r) => (
                  <For each={[0, 1]}>
                    {(c) => {
                      const busy = i() * 2 + c < props.data.sandbox.runners_busy * 2 && (r + c) % 2 === 0;
                      const [px, py] = project(f.x + Math.max(0.7, f.w), f.y + 0.25 + c * 0.4, 20 + r * 12);
                      return <circle cx={px} cy={py} r="1.8" fill={busy ? '#F2B533' : '#3FBF6E'} class={busy ? 'floor__led--busy' : undefined} />;
                    }}
                  </For>
                )}
              </For>
            </g>
          )}
        </For>

        {/* Shelves, sofa, table, plants, lamp, CEO desk, glass */}
        <For each={furniture('SHELF')}>
          {(f) => (
            <g>
              <Box x={f.x} y={f.y} w={Math.max(0.5, f.w)} d={Math.max(1.6, f.h)} z1={96} top={C().woodT} left={C().woodL} right={C().woodR} />
              <For each={[24, 48, 72]}>
                {(z, k) => (
                  <polygon
                    points={pts([project(f.x + Math.max(0.5, f.w), f.y + 0.1, z), project(f.x + Math.max(0.5, f.w), f.y + Math.max(1.6, f.h) - 0.1, z), project(f.x + Math.max(0.5, f.w), f.y + Math.max(1.6, f.h) - 0.1, z + 16), project(f.x + Math.max(0.5, f.w), f.y + 0.1, z + 16)])}
                    fill={C().books[(k() + Math.round(f.y)) % C().books.length]}
                  />
                )}
              </For>
            </g>
          )}
        </For>
        <For each={furniture('SOFA')}>{(f) => <Box x={f.x} y={f.y} w={f.w} d={f.h} z1={22} top={C().sofaT} left={C().sofa} right={C().sofa} />}</For>
        <For each={furniture('ROUND_TABLE')}>
          {(f) => {
            const [cx, cy] = project(f.x + f.w / 2, f.y + f.h / 2, 26);
            return <ellipse cx={cx} cy={cy} rx={f.w * 30} ry={f.h * 15} fill={C().woodT} stroke={C().woodR} stroke-width="2" />;
          }}
        </For>
        <For each={furniture('PLANT')}>
          {(f) => {
            const [cx, cy] = project(f.x + 0.4, f.y + 0.4, 40);
            return (
              <g>
                <Box x={f.x + 0.1} y={f.y + 0.1} w={0.6} d={0.6} z1={20} top={C().pot} left={C().pot} right={C().pot} />
                <circle cx={cx} cy={cy} r="13" fill={C().leaf} />
                <circle cx={cx - 7} cy={cy + 6} r="8" fill={C().leaf} opacity="0.85" />
              </g>
            );
          }}
        </For>
        <For each={furniture('LAMP')}>
          {(f) => {
            const [bx, by] = project(f.x + 0.3, f.y + 0.3, 0);
            const [tx, ty] = project(f.x + 0.3, f.y + 0.3, 92);
            return (
              <g>
                <Show when={props.night}>
                  <ellipse cx={bx} cy={by} rx="46" ry="23" fill="#F2C45A" opacity="0.12" />
                </Show>
                <line x1={bx} y1={by} x2={tx} y2={ty} stroke={C().lampPole} stroke-width="3" />
                <polygon points={`${tx - 12},${ty + 12} ${tx + 12},${ty + 12} ${tx + 7},${ty - 4} ${tx - 7},${ty - 4}`} fill={C().lampShade} />
              </g>
            );
          }}
        </For>
        <For each={furniture('CEO_DESK')}>
          {(f) => (
            <g>
              <Box x={f.x} y={f.y} w={Math.max(2, f.w)} d={Math.max(1, f.h)} z1={24} top={C().deskTop} left={C().deskL} right={C().deskR} />
              <Box x={f.x + 0.6} y={f.y + 0.15} w={0.9} d={0.08} z0={26} z1={50} top={C().mon} left="#2F55D4" right={C().monS} />
            </g>
          )}
        </For>
        <For each={furniture('GLASS_WALL')}>
          {(f) => {
            const alongX = f.w >= f.h;
            const a: Pt[] = alongX
              ? [project(f.x, f.y, 0), project(f.x + f.w, f.y, 0), project(f.x + f.w, f.y, 110), project(f.x, f.y, 110)]
              : [project(f.x, f.y, 0), project(f.x, f.y + f.h, 0), project(f.x, f.y + f.h, 110), project(f.x, f.y, 110)];
            return <polygon points={pts(a)} fill={C().glassF} stroke={C().glassS} stroke-width="1.5" />;
          }}
        </For>

        {/* Desks, back to front, with people */}
        <For each={seats()}>
          {(s) => {
            const a = () => s.agent;
            const vs = () => (a() ? visibleState(a()!) : 'idle');
            const col = () => STATE_COL[vs()];
            const away = () => !!(a() && walking(a()!.id));
            const screen = () => (vs() === 'paused' && props.night ? '#1E2128' : col().scr);
            const dim = () => (vs() === 'paused' ? 0.72 : 1);
            return (
              <Show
                when={a()}
                fallback={
                  <polygon
                    points={pts([project(s.slot.x, s.slot.y), project(s.slot.x + 2, s.slot.y), project(s.slot.x + 2, s.slot.y + 1), project(s.slot.x, s.slot.y + 1)])}
                    fill="none"
                    stroke={C().dash}
                    stroke-width="1.5"
                    stroke-dasharray="5 4"
                  />
                }
              >
                <g opacity={dim()}>
                  {/* glow under an active screen */}
                  <Show when={vs() !== 'paused'}>
                    <ellipse
                      cx={project(s.slot.x + 1, s.slot.y + 0.5)[0]}
                      cy={project(s.slot.x + 1, s.slot.y + 0.5)[1]}
                      rx="52"
                      ry="24"
                      fill={col().scr}
                      opacity={C().glow * 0.35}
                    />
                  </Show>
                  <Box x={s.slot.x} y={s.slot.y} w={2} d={1} z1={24} top={C().deskTop} left={C().deskL} right={C().deskR} />
                  {/* monitor: frame and screen */}
                  <Box x={s.slot.x + 0.55} y={s.slot.y + 0.12} w={0.9} d={0.08} z0={27} z1={50} top={C().mon} left={screen()} right={C().monS} />
                  <Show when={vs() === 'working'}>
                    <For each={[0, 1, 2]}>
                      {(k) => {
                        const [x1, y1] = project(s.slot.x + 0.65, s.slot.y + 0.2, 44 - k * 5);
                        const [x2, y2] = project(s.slot.x + 1.2 - k * 0.12, s.slot.y + 0.2, 44 - k * 5);
                        return <line x1={x1} y1={y1} x2={x2} y2={y2} stroke="#3D2A00" stroke-width="1.2" opacity="0.6" />;
                      }}
                    </For>
                  </Show>
                  {/* paper stack = queue depth */}
                  <For each={Array.from({ length: Math.min(4, queueDepth(a()!.id)) }, (_, k) => k)}>
                    {(k) => <Box x={s.slot.x + 1.55} y={s.slot.y + 0.3} w={0.32} d={0.4} z0={24 + k * 3} z1={26.5 + k * 3} top={C().paper} left={C().paperS} right={C().paperS} />}
                  </For>
                  {/* mug when idle */}
                  <Show when={vs() === 'idle'}>
                    <Box x={s.slot.x + 0.2} y={s.slot.y + 0.55} w={0.16} d={0.16} z0={24} z1={31} top="#B0A99B" left={C().paper} right={C().paperS} />
                  </Show>
                </g>
                <Show when={!away() && !isScrumMaster(a()!)}>
                  <Person agent={a()!} at={s.slot.seat} state={vs()} palette={C()} selected={props.selectedId === a()!.id} seated />
                </Show>
              </Show>
            );
          }}
        </For>

        {/* The Scrum Master stands by the board */}
        <For each={agents().filter((a) => isScrumMaster(a) && !walking(a.id))}>
          {(a) => <Person agent={a} at={props.data.layout.board_station} state={visibleState(a)} palette={C()} selected={props.selectedId === a.id} />}
        </For>

        {/* Walks: dotted path with an arrival chevron, the walker moving along it */}
        <For each={walks()}>
          {(wk) => {
            const a = () => props.data.agents[wk.agentId];
            const [fx, fy] = project(wk.from.x, wk.from.y);
            const [tx, ty] = project(wk.to.x, wk.to.y);
            const ang = (Math.atan2(ty - fy, tx - fx) * 180) / Math.PI;
            return (
              <Show when={a()}>
                <g>
                  <line x1={fx} y1={fy} x2={tx} y2={ty} stroke={C().path} stroke-width="2" stroke-dasharray="2 6" stroke-linecap="round" opacity="0.8" />
                  <path d="M-6,-5 L2,0 L-6,5" transform={`translate(${tx},${ty}) rotate(${ang})`} fill="none" stroke={C().path} stroke-width="2" stroke-linecap="round" />
                  <Person agent={a()!} at={walkPos(wk)} state={visibleState(a()!)} palette={C()} selected={props.selectedId === wk.agentId} />
                </g>
              </Show>
            );
          }}
        </For>

        {/* Consults: a dotted curved link between two heads, with a "?" bubble */}
        <For each={openConsults()}>
          {(c) => {
            const from = () => props.data.agents[c.from_agent_id];
            const to = () => props.data.agents[c.to_agent_id];
            return (
              <Show when={from() && to()}>
                {(() => {
                  const p1 = agentSpot(props.data, from()!);
                  const p2 = agentSpot(props.data, to()!);
                  const [x1, y1] = project(p1.x, p1.y, 66);
                  const [x2, y2] = project(p2.x, p2.y, 66);
                  const mx = (x1 + x2) / 2;
                  const my = Math.min(y1, y2) - 46;
                  return (
                    <g>
                      <path d={`M${x1},${y1} Q${mx},${my} ${x2},${y2}`} fill="none" stroke={C().path} stroke-width="2" stroke-dasharray="3 5" stroke-linecap="round" />
                      <circle cx={mx} cy={(y1 + y2) / 2 - 23} r="11" fill={C().path} />
                      <text x={mx} y={(y1 + y2) / 2 - 19} text-anchor="middle" font-size="13" font-weight="700" fill="#FFFFFF" font-family="var(--font-ui)">
                        ?
                      </text>
                    </g>
                  );
                })()}
              </Show>
            );
          }}
        </For>
      </svg>

      {/* HTML overlays: name tags, open desks, hotspots */}
      <div class="floor__overlay">
        <For each={agents()}>
          {(a) => {
            const wk = () => walking(a.id);
            const spot = () => (wk() ? walkPos(wk()!) : agentSpot(props.data, a));
            const vs = () => visibleState(a);
            const pos = () => pct(project(spot().x, spot().y, 92));
            // The name starts with the tag's own text (WCAG 2.5.3), then what the dot's colour says.
            return (
              <button
                type="button"
                class="floor-tag"
                data-mode={tagMode()}
                data-selected={props.selectedId === a.id ? 'true' : 'false'}
                style={pos()}
                aria-pressed={props.selectedId === a.id}
                onClick={() => props.onPick(a.id)}
              >
                <span class="floor-tag__dot" aria-hidden="true" style={{ background: STATE_COL[vs()].ring }} />
                <Show when={tagMode() === 'tag'}>
                  <span class="floor-tag__name">{a.name}</span>{' '}
                  <Show when={a.status_bubble && vs() !== 'idle'}>
                    <span class="floor-tag__bubble">{a.status_bubble}</span>
                  </Show>
                </Show>
                <Show when={tagMode() === 'token'}>
                  <span class="floor-tag__initial" aria-hidden="true" style={{ background: a.avatar_tint, color: tintInk(a.avatar_tint) }}>
                    {initial(a.name)}
                  </span>
                  <span class="visually-hidden">{a.name}</span>
                </Show>
                <span class="visually-hidden">{`, ${shortRole(a)}, ${stateLabel(vs())}. ${agentActivity(props.data, a, props.now)}. Show in the inspector`}</span>
                <Show when={vs() === 'error'}>
                  <span class="floor-tag__beacon" aria-hidden="true" />
                </Show>
              </button>
            );
          }}
        </For>
        <For each={seats().filter((s) => !s.agent)}>
          {(s) => (
            <button type="button" class="floor-hire" style={pct(project(s.slot.x + 1, s.slot.y + 0.5, 12))} onClick={() => props.onHire(s.slot.id)}>
              <span aria-hidden="true">+ </span>Hire<span class="visually-hidden"> someone for open desk {s.slot.id}</span>
            </button>
          )}
        </For>
        <For each={L().hotspots.filter((hs) => hs.kind !== 'HIRE')}>
          {(hs) => (
            <button type="button" class="floor-hotspot" data-kind={hs.kind} style={pct(project(hs.x, hs.y, hs.kind === 'SPRINT_BOARD' ? 140 : 10))} onClick={() => props.onHotspot(hs)}>
              {hs.kind === 'SANDBOX' ? `Sandbox · ${props.data.sandbox.runners_busy} of ${props.data.sandbox.runners_max} busy` : hs.label}
            </button>
          )}
        </For>
      </div>
    </div>
  );
}

/** A person: halo in the state colour, chair when seated, body, head and hair. */
function Person(props: { agent: Agent; at: FloorPoint; state: VisibleState; palette: Palette; selected: boolean; seated?: boolean }): JSX.Element {
  const p = () => project(props.at.x, props.at.y);
  const ring = () => STATE_COL[props.state].ring;
  const shirt = () => shirtColour(props.agent.avatar_tint);
  // From who the person is, not their generated id: Kai looks the same in every office.
  const seed = () => hashOf(`${props.agent.name}|${props.agent.avatar_sprite}`);
  const skin = () => SKIN[seed() % SKIN.length];
  const hair = () => HAIR[(seed() >> 3) % HAIR.length];
  const style = () => (['long', 'short', 'bun'] as const)[(seed() >> 5) % 3];
  const lift = () => (props.seated ? 10 : 0);
  return (
    <g class="floor-person" opacity={props.state === 'paused' ? 0.72 : 1}>
      <ellipse cx={p()[0]} cy={p()[1]} rx="24" ry="12" fill={ring()} opacity={props.palette.halo} stroke={ring()} stroke-width="1.5" stroke-opacity="0.55" />
      <Show when={props.selected}>
        <ellipse cx={p()[0]} cy={p()[1]} rx="31" ry="15.5" fill="none" stroke={props.palette.path} stroke-width="2" stroke-dasharray="5 4" />
      </Show>
      <Show when={props.seated}>
        <rect x={p()[0] - 10} y={p()[1] - 24} width="20" height="18" rx="5" fill={props.palette.chair} />
      </Show>
      {/* legs when standing */}
      <Show when={!props.seated}>
        <rect x={p()[0] - 6} y={p()[1] - 18} width="5" height="17" rx="2" fill="#3B4152" />
        <rect x={p()[0] + 1} y={p()[1] - 18} width="5" height="17" rx="2" fill="#3B4152" />
      </Show>
      <path
        d={`M${p()[0] - 11},${p()[1] - 16 - lift()} q0,-20 11,-21 q11,1 11,21 z`}
        fill={shirt()}
      />
      <circle cx={p()[0]} cy={p()[1] - 45 - lift()} r="8.5" fill={skin()} />
      <path
        d={
          style() === 'long'
            ? `M${p()[0] - 9},${p()[1] - 43 - lift()} q-1,-12 9,-12 q10,0 9,12 l0,8 l-3,-6 q-6,-8 -12,0 l-3,6 z`
            : style() === 'bun'
              ? `M${p()[0] - 8.5},${p()[1] - 46 - lift()} q0,-9 8.5,-9 q8.5,0 8.5,9 q-8.5,-5 -17,0 z M${p()[0] - 4},${p()[1] - 57 - lift()} a4,4 0 1,0 8,0 a4,4 0 1,0 -8,0`
              : `M${p()[0] - 8.5},${p()[1] - 45 - lift()} q0,-10 8.5,-10 q8.5,0 8.5,10 q-8.5,-4 -17,0 z`
        }
        fill={hair()}
      />
    </g>
  );
}
