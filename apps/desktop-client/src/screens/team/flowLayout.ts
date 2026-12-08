// Lays out the workflow graph (plan P2.16). elkjs places the handoff graph left to right with
// orthogonal, merged edges (the artboard's buses). Rework loops and consult lines are routed
// afterwards around the placed desks, the way the artboard draws them: out of the top or bottom
// of a desk, along the nearest clear lane, and into the other desk.

import type { ELK, ElkExtendedEdge, ElkNode } from 'elkjs/lib/elk-api';
import { BRIEF, DONE, type FlowEdge, type FlowModel, type FlowNode } from './flow';

export const NODE_W = 136;
export const NODE_H = 64;
export const GATE_H = 96;
export const LANE_H = 44;
const PAD = 48;
const LANE_GAP = 28;
const LANE_PAD_BOTTOM = 24;
const MIN_WIDTH = 760;
/** How far a lane sits from the desks it passes. */
const LANE_OFFSET = 24;
/** The arrowhead's tip sits this far past the end of its line. */
const ARROW_TIP = 4;

export interface Pt {
  x: number;
  y: number;
}
export interface Box {
  x: number;
  y: number;
  w: number;
  h: number;
}
export interface PlacedNode {
  node: FlowNode;
  box: Box;
}
export interface Caption {
  text: string;
  box: Box;
  align: 'center' | 'left';
}
export interface PlacedEdge {
  edge: FlowEdge;
  points: Pt[];
  caption: Caption | null;
}
export interface FlowLayout {
  width: number;
  height: number;
  nodes: PlacedNode[];
  edges: PlacedEdge[];
  /** The Scrum lane under the graph, when the office has a Scrum Master. */
  lane: Box | null;
}

let engine: Promise<ELK> | null = null;
function elk(): Promise<ELK> {
  engine ??= import('elkjs/lib/elk.bundled.js').then((m) => new m.default());
  return engine;
}

const LAYOUT_OPTIONS: Record<string, string> = {
  'elk.algorithm': 'layered',
  'elk.direction': 'RIGHT',
  'elk.edgeRouting': 'ORTHOGONAL',
  'elk.layered.mergeEdges': 'true',
  'elk.spacing.nodeNode': '46',
  'elk.layered.spacing.nodeNodeBetweenLayers': '48',
  'elk.spacing.edgeNode': '16',
  'elk.spacing.edgeEdge': '12',
  'elk.layered.spacing.edgeNodeBetweenLayers': '24',
  'elk.layered.spacing.edgeEdgeBetweenLayers': '12',
  'elk.layered.nodePlacement.strategy': 'BRANDES_KOEPF',
  'elk.layered.nodePlacement.bk.fixedAlignment': 'BALANCED',
  'elk.layered.cycleBreaking.strategy': 'MODEL_ORDER',
  'elk.layered.thoroughness': '20',
  'elk.separateConnectedComponents': 'true',
  'elk.spacing.componentComponent': '48',
  'elk.padding': '[top=0,left=0,bottom=0,right=0]',
};

/**
 * Handoff order for elkjs: depth-first from the brief, so a loop's edge back to an earlier desk
 * is the one reversed. Your brief comes first and Done last.
 */
export function modelOrder(nodes: readonly FlowNode[], edges: readonly FlowEdge[]): string[] {
  const out = new Map<string, string[]>(nodes.map((n) => [n.id, []]));
  const handoffs = edges.filter((e) => e.kind === 'handoff');
  for (const e of handoffs) out.get(e.from)?.push(e.to);
  const incoming = new Set(handoffs.map((e) => e.to));
  const seen = new Set<string>();
  const post: string[] = [];
  const visit = (id: string) => {
    if (seen.has(id)) return;
    seen.add(id);
    for (const t of out.get(id) ?? []) visit(t);
    post.push(id);
  };
  if (out.has(BRIEF)) visit(BRIEF);
  for (const n of nodes) if (!incoming.has(n.id)) visit(n.id);
  for (const n of nodes) visit(n.id);
  const order = post.reverse().filter((id) => id !== BRIEF && id !== DONE);
  if (out.has(BRIEF)) order.unshift(BRIEF);
  if (out.has(DONE)) order.push(DONE);
  return order;
}

// ---- Geometry --------------------------------------------------------------------------------

interface Seg {
  a: Pt;
  b: Pt;
  /** Lines from one source (a rework bus) may share a lane. */
  owner: string;
}

const vertical = (s: Seg) => Math.abs(s.a.x - s.b.x) < 0.5;
const horizontal = (s: Seg) => Math.abs(s.a.y - s.b.y) < 0.5;

function segments(points: readonly Pt[], owner: string): Seg[] {
  const out: Seg[] = [];
  for (let i = 0; i < points.length - 1; i++) out.push({ a: points[i], b: points[i + 1], owner });
  return out;
}

function inflate(b: Box, m: number): Box {
  return { x: b.x - m, y: b.y - m, w: b.w + 2 * m, h: b.h + 2 * m };
}

function hitsBox(s: Seg, box: Box): boolean {
  const minX = Math.min(s.a.x, s.b.x);
  const maxX = Math.max(s.a.x, s.b.x);
  const minY = Math.min(s.a.y, s.b.y);
  const maxY = Math.max(s.a.y, s.b.y);
  return maxX >= box.x && minX <= box.x + box.w && maxY >= box.y && minY <= box.y + box.h;
}

function boxesMeet(a: Box, b: Box): boolean {
  return a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;
}

function crosses(p: Seg, q: Seg): boolean {
  const v = vertical(p) && horizontal(q) ? p : vertical(q) && horizontal(p) ? q : null;
  if (!v) return false;
  const h = v === p ? q : p;
  const x = v.a.x;
  const y = h.a.y;
  return x > Math.min(h.a.x, h.b.x) + 0.5 && x < Math.max(h.a.x, h.b.x) - 0.5 && y > Math.min(v.a.y, v.b.y) + 0.5 && y < Math.max(v.a.y, v.b.y) - 0.5;
}

function overlap(a1: number, a2: number, b1: number, b2: number): number {
  return Math.min(Math.max(a1, a2), Math.max(b1, b2)) - Math.max(Math.min(a1, a2), Math.min(b1, b2));
}

function runsAlong(p: Seg, q: Seg): boolean {
  if (vertical(p) && vertical(q)) return Math.abs(p.a.x - q.a.x) < 6 && overlap(p.a.y, p.b.y, q.a.y, q.b.y) > 4;
  if (horizontal(p) && horizontal(q)) return Math.abs(p.a.y - q.a.y) < 6 && overlap(p.a.x, p.b.x, q.a.x, q.b.x) > 4;
  return false;
}

function length(points: readonly Pt[]): number {
  let n = 0;
  for (let i = 0; i < points.length - 1; i++) n += Math.abs(points[i + 1].x - points[i].x) + Math.abs(points[i + 1].y - points[i].y);
  return n;
}

/** Pulls the last point back so the arrowhead's tip lands on the desk's edge. */
function trimForArrow(points: Pt[]): Pt[] {
  if (points.length < 2) return points;
  const out = points.map((p) => ({ ...p }));
  const end = out[out.length - 1];
  const prev = out[out.length - 2];
  const dx = end.x - prev.x;
  const dy = end.y - prev.y;
  const len = Math.hypot(dx, dy);
  if (len <= ARROW_TIP) return out;
  end.x -= (dx / len) * ARROW_TIP;
  end.y -= (dy / len) * ARROW_TIP;
  return out;
}

/** Caption width at 13px Inter, roughly. */
function textWidth(text: string): number {
  return Math.ceil(text.length * 7.2) + 8;
}

// ---- Loop routing ----------------------------------------------------------------------------

type Side = 'top' | 'bottom';
const SIDE_OFFSETS = [0, 23, -23, 46, -46];
const CONSULT_OFFSETS = [-23, 23, -46, 46, 0];

/** Where lines leave and enter desks along the top and bottom edges. */
class Ports {
  private taken = new Map<string, number[]>();
  private shared = new Map<string, number>();
  peek(node: string, side: Side, key: string | null, prefer: readonly number[]): number {
    if (key) {
      const s = this.shared.get(`${node}:${side}:${key}`);
      if (s !== undefined) return s;
    }
    const used = this.taken.get(`${node}:${side}`) ?? [];
    return prefer.find((o) => !used.includes(o)) ?? prefer[0];
  }
  take(node: string, side: Side, key: string | null, offset: number): void {
    const k = `${node}:${side}`;
    const used = this.taken.get(k) ?? [];
    if (!used.includes(offset)) used.push(offset);
    this.taken.set(k, used);
    if (key) this.shared.set(`${node}:${side}:${key}`, offset);
  }
}

interface Ctx {
  nodes: { id: string; box: Box }[];
  handoffSegs: Seg[];
  loopSegs: Seg[];
  captions: Box[];
  ports: Ports;
  top: number;
  bottom: number;
}

interface LoopRoute {
  points: Pt[];
  laneY: number;
  dir: 'up' | 'down';
  sOffset: number;
  tOffset: number;
  caption: Caption | null;
  cost: number;
}

function laneYs(dir: 'up' | 'down', s: Box, t: Box, ctx: Ctx): number[] {
  const ys = new Set<number>();
  if (dir === 'up') {
    const near = Math.min(s.y, t.y) - LANE_OFFSET;
    ys.add(near).add(near - 12);
    for (const n of ctx.nodes) {
      const y = n.box.y - LANE_OFFSET;
      if (y < near) ys.add(y).add(y - 12);
    }
    for (let k = 0; k < 5; k++) ys.add(ctx.top - 28 - 12 * k);
    return [...ys].sort((a, b) => b - a);
  }
  const near = Math.max(s.y + s.h, t.y + t.h) + LANE_OFFSET;
  ys.add(near).add(near + 12);
  for (const n of ctx.nodes) {
    const y = n.box.y + n.box.h + LANE_OFFSET;
    if (y > near) ys.add(y).add(y + 12);
  }
  for (let k = 0; k < 5; k++) ys.add(ctx.bottom + 28 + 12 * k);
  return [...ys].sort((a, b) => a - b);
}

function routeLoop(
  edge: FlowEdge,
  s: { id: string; box: Box },
  t: { id: string; box: Box },
  ctx: Ctx,
  opts: { shareExit: boolean; prefer: readonly number[]; caption: string | null },
): LoopRoute {
  let best: LoopRoute | null = null;
  for (const dir of ['up', 'down'] as const) {
    const side: Side = dir === 'up' ? 'top' : 'bottom';
    const sOffset = ctx.ports.peek(s.id, side, opts.shareExit ? `out:${edge.kind}` : null, opts.prefer);
    const tOffset = ctx.ports.peek(t.id, side, null, opts.prefer);
    const sx = s.box.x + s.box.w / 2 + sOffset;
    const tx = t.box.x + t.box.w / 2 + tOffset;
    const sy = dir === 'up' ? s.box.y : s.box.y + s.box.h;
    const ty = dir === 'up' ? t.box.y : t.box.y + t.box.h;
    for (const y of laneYs(dir, s.box, t.box, ctx)) {
      const points = [
        { x: sx, y: sy },
        { x: sx, y },
        { x: tx, y },
        { x: tx, y: ty },
      ];
      const segs = segments(points, edge.from);
      const blocked =
        ctx.nodes.some((n) => n.id !== s.id && hitsBox(segs[0], inflate(n.box, 6))) ||
        ctx.nodes.some((n) => hitsBox(segs[1], inflate(n.box, 6))) ||
        ctx.nodes.some((n) => n.id !== t.id && hitsBox(segs[2], inflate(n.box, 6)));
      if (blocked) continue;
      let caption: Caption | null = null;
      let cost = length(points);
      if (opts.caption) {
        const w = textWidth(opts.caption);
        const mid = (sx + tx) / 2;
        const box = { x: mid - w / 2, y: dir === 'up' ? y - 28 : y + 12, w, h: 16 };
        caption = { text: opts.caption, box, align: 'center' };
        if (ctx.nodes.some((n) => boxesMeet(box, inflate(n.box, 4)))) cost += 400;
        if (ctx.captions.some((c) => boxesMeet(box, c))) cost += 300;
      }
      for (const seg of segs) {
        for (const h of ctx.handoffSegs) {
          if (crosses(seg, h)) cost += 220;
          if (runsAlong(seg, h)) cost += 1500;
        }
        for (const l of ctx.loopSegs) {
          if (crosses(seg, l)) cost += 140;
          if (l.owner !== seg.owner && runsAlong(seg, l)) cost += 1500;
        }
      }
      if (!best || cost < best.cost) best = { points, laneY: y, dir, sOffset, tOffset, caption, cost };
    }
  }
  if (best) return best;
  // Nothing is clear: take the outermost lane over the top and let it pass behind desks.
  const sOffset = ctx.ports.peek(s.id, 'top', opts.shareExit ? `out:${edge.kind}` : null, opts.prefer);
  const tOffset = ctx.ports.peek(t.id, 'top', null, opts.prefer);
  const sx = s.box.x + s.box.w / 2 + sOffset;
  const tx = t.box.x + t.box.w / 2 + tOffset;
  const y = ctx.top - 28;
  const points = [
    { x: sx, y: s.box.y },
    { x: sx, y },
    { x: tx, y },
    { x: tx, y: t.box.y },
  ];
  const caption = opts.caption
    ? { text: opts.caption, box: { x: (sx + tx) / 2 - textWidth(opts.caption) / 2, y: y - 28, w: textWidth(opts.caption), h: 16 }, align: 'center' as const }
    : null;
  return { points, laneY: y, dir: 'up', sOffset, tOffset, caption, cost: Infinity };
}

// ---- Layout ----------------------------------------------------------------------------------

export async function layoutFlow(model: FlowModel): Promise<FlowLayout> {
  const byId = new Map(model.nodes.map((n) => [n.id, n]));
  const order = modelOrder(model.nodes, model.edges);
  const handoffs = model.edges.filter((e) => e.kind === 'handoff');
  const graph: ElkNode = {
    id: 'root',
    layoutOptions: LAYOUT_OPTIONS,
    children: order.map((id) => {
      const n = byId.get(id)!;
      const constraint = id === BRIEF ? 'FIRST' : id === DONE ? 'LAST' : null;
      return {
        id,
        width: NODE_W,
        height: n.kind === 'gate' ? GATE_H : NODE_H,
        layoutOptions: constraint ? { 'elk.layered.layering.layerConstraint': constraint } : undefined,
      };
    }),
    edges: handoffs.map((e): ElkExtendedEdge => ({ id: e.id, sources: [e.from], targets: [e.to] })),
  };
  const out = model.nodes.length ? await (await elk()).layout(graph) : { ...graph, children: [], edges: [] };

  const placed: { id: string; box: Box }[] = (out.children ?? []).map((c) => ({
    id: c.id,
    box: { x: c.x ?? 0, y: c.y ?? 0, w: c.width ?? NODE_W, h: c.height ?? NODE_H },
  }));
  const boxOf = new Map(placed.map((p) => [p.id, p]));

  const edges: PlacedEdge[] = [];
  const handoffSegs: Seg[] = [];
  for (const e of (out.edges ?? []) as ElkExtendedEdge[]) {
    const edge = handoffs.find((h) => h.id === e.id);
    const section = e.sections?.[0];
    if (!edge || !section) continue;
    const points = [section.startPoint, ...(section.bendPoints ?? []), section.endPoint].map((p) => ({ x: p.x, y: p.y }));
    handoffSegs.push(...segments(points, edge.from));
    edges.push({ edge, points: trimForArrow(points), caption: null });
  }

  const ys = placed.flatMap((p) => [p.box.y, p.box.y + p.box.h]);
  const ctx: Ctx = {
    nodes: placed,
    handoffSegs,
    loopSegs: [],
    captions: [],
    ports: new Ports(),
    top: ys.length ? Math.min(...ys) : 0,
    bottom: ys.length ? Math.max(...ys) : 0,
  };

  // Rework first (the longer loops), grouped by source so one source's loops share a bus.
  const rework = model.edges.filter((e) => e.kind === 'rework');
  const busCaptions = new Set<string>();
  for (const edge of rework) {
    const s = boxOf.get(edge.from);
    const t = boxOf.get(edge.to);
    if (!s || !t) continue;
    const r = routeLoop(edge, s, t, ctx, { shareExit: true, prefer: SIDE_OFFSETS, caption: edge.caption ?? null });
    const side: Side = r.dir === 'up' ? 'top' : 'bottom';
    ctx.ports.take(s.id, side, `out:${edge.kind}`, r.sOffset);
    ctx.ports.take(t.id, side, null, r.tOffset);
    ctx.loopSegs.push(...segments(r.points, edge.from));
    // One caption per bus: the loops one desk sends over the top (or underneath) say it once.
    const busKey = `${edge.from}:${r.dir}:${edge.caption ?? ''}`;
    let caption = r.caption;
    if (busCaptions.has(busKey)) caption = null;
    busCaptions.add(busKey);
    if (caption) ctx.captions.push(caption.box);
    edges.push({ edge, points: trimForArrow(r.points), caption });
  }

  for (const edge of model.edges.filter((e) => e.kind === 'consult')) {
    const s = boxOf.get(edge.from);
    const t = boxOf.get(edge.to);
    if (!s || !t) continue;
    const sc = s.box.x + s.box.w / 2;
    const tc = t.box.x + t.box.w / 2;
    if (Math.abs(sc - tc) < 1) {
      // Same column: a straight line between the facing edges, as on the artboard.
      const upper = s.box.y < t.box.y ? s : t;
      const lower = upper === s ? t : s;
      const offset = Math.min(ctx.ports.peek(upper.id, 'bottom', null, CONSULT_OFFSETS), ctx.ports.peek(lower.id, 'top', null, CONSULT_OFFSETS));
      const x = sc + offset;
      const points = [
        { x, y: upper.box.y + upper.box.h },
        { x, y: lower.box.y },
      ];
      const seg = segments(points, edge.from)[0];
      const clear = !ctx.nodes.some((n) => n.id !== upper.id && n.id !== lower.id && hitsBox(seg, inflate(n.box, 4)));
      if (clear) {
        ctx.ports.take(upper.id, 'bottom', null, offset);
        ctx.ports.take(lower.id, 'top', null, offset);
        ctx.loopSegs.push(seg);
        const mid = (points[0].y + points[1].y) / 2;
        const w = textWidth(edge.caption ?? 'consult');
        const caption: Caption = { text: edge.caption ?? 'consult', box: { x: x + 12, y: mid - 8, w, h: 16 }, align: 'left' };
        ctx.captions.push(caption.box);
        edges.push({ edge, points, caption });
        continue;
      }
    }
    const r = routeLoop(edge, s, t, ctx, { shareExit: false, prefer: CONSULT_OFFSETS, caption: edge.caption ?? null });
    const side: Side = r.dir === 'up' ? 'top' : 'bottom';
    ctx.ports.take(s.id, side, null, r.sOffset);
    ctx.ports.take(t.id, side, null, r.tOffset);
    ctx.loopSegs.push(...segments(r.points, edge.from));
    if (r.caption) ctx.captions.push(r.caption.box);
    edges.push({ edge, points: r.points, caption: r.caption });
  }

  // Move everything inside the padding and put the Scrum lane underneath.
  let minX = Infinity;
  let minY = Infinity;
  let maxX = -Infinity;
  let maxY = -Infinity;
  const grow = (x: number, y: number) => {
    minX = Math.min(minX, x);
    minY = Math.min(minY, y);
    maxX = Math.max(maxX, x);
    maxY = Math.max(maxY, y);
  };
  for (const p of placed) {
    grow(p.box.x, p.box.y);
    grow(p.box.x + p.box.w, p.box.y + p.box.h);
  }
  for (const e of edges) {
    for (const p of e.points) grow(p.x, p.y);
    if (e.caption) {
      grow(e.caption.box.x, e.caption.box.y);
      grow(e.caption.box.x + e.caption.box.w, e.caption.box.y + e.caption.box.h);
    }
  }
  if (!Number.isFinite(minX)) {
    minX = 0;
    minY = 0;
    maxX = 0;
    maxY = 0;
  }
  const dx = PAD - minX;
  const dy = PAD - minY;
  // Whole pixels keep 2px lines and desk text crisp.
  const shift = (p: Pt): Pt => ({ x: Math.round(p.x + dx), y: Math.round(p.y + dy) });
  const shiftBox = (b: Box): Box => ({ ...b, ...shift(b) });
  const width = Math.max(MIN_WIDTH, Math.ceil(maxX - minX + 2 * PAD));
  const contentBottom = maxY - minY + PAD;
  const lane = model.scrum.length ? { x: PAD, y: Math.ceil(contentBottom + LANE_GAP), w: width - 2 * PAD, h: LANE_H } : null;
  const height = lane ? lane.y + LANE_H + LANE_PAD_BOTTOM : Math.ceil(contentBottom + PAD);

  return {
    width,
    height,
    lane,
    nodes: placed.map((p) => ({ node: byId.get(p.id)!, box: shiftBox(p.box) })),
    edges: edges.map((e) => ({
      edge: e.edge,
      points: e.points.map(shift),
      caption: e.caption ? { ...e.caption, box: shiftBox(e.caption.box) } : null,
    })),
  };
}

/** An SVG path through the points, with small rounded corners. */
export function pathOf(points: readonly Pt[], radius = 0): string {
  if (!points.length) return '';
  let d = `M ${points[0].x} ${points[0].y}`;
  for (let i = 1; i < points.length; i++) {
    const p = points[i];
    const prev = points[i - 1];
    const next = points[i + 1];
    if (!next) {
      d += ` L ${p.x} ${p.y}`;
      break;
    }
    const inLen = Math.hypot(p.x - prev.x, p.y - prev.y);
    const outLen = Math.hypot(next.x - p.x, next.y - p.y);
    const r = Math.min(radius, inLen / 2, outLen / 2);
    if (r < 1) {
      d += ` L ${p.x} ${p.y}`;
      continue;
    }
    const ax = p.x - ((p.x - prev.x) / inLen) * r;
    const ay = p.y - ((p.y - prev.y) / inLen) * r;
    const bx = p.x + ((next.x - p.x) / outLen) * r;
    const by = p.y + ((next.y - p.y) / outLen) * r;
    d += ` L ${ax} ${ay} Q ${p.x} ${p.y} ${bx} ${by}`;
  }
  return d;
}
