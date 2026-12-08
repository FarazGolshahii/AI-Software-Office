import { Show, type JSX } from 'solid-js';
import { STATUS, statusVar, type VisibleState } from '../../design/status';
import { initial, money } from '../../lib/format';
import { stateLabel, tintInk, visibleState } from '../../stores/selectors';
import type { Agent } from '../../protocol';

/** State colour of the glyph (dark on amber, white elsewhere). */
function glyphColor(v: VisibleState): string {
  return v === 'working' ? 'var(--working-glyph)' : '#FFFFFF';
}

/** The 12 × 12 status glyph on a filled circle (DS-States). */
export function StatusGlyph(props: { state: VisibleState; size?: number }) {
  return (
    <svg width={props.size ?? 14} height={props.size ?? 14} viewBox="0 0 12 12" aria-hidden="true" style={{ flex: 'none' }}>
      <circle cx="6" cy="6" r="6" fill={statusVar(props.state)} />
      <path
        d={STATUS[props.state].glyph}
        fill="none"
        stroke={glyphColor(props.state)}
        stroke-width="1.7"
        stroke-linecap="round"
        stroke-linejoin="round"
      />
    </svg>
  );
}

/** Pill with the glyph and the state word (AgentRow, tables). */
export function StatusPill(props: { state: VisibleState; label?: string; floor?: boolean }) {
  return (
    <span class="status-pill" style={{ background: statusVar(props.state, 'tint'), color: statusVar(props.state, 'ink') }}>
      <StatusGlyph state={props.state} />
      {props.label ?? stateLabel(props.state, props.floor ?? false)}
    </span>
  );
}

/** Pill with a dot (inspector headers: "Working · coding"). */
export function StatusDotPill(props: { state: VisibleState; label: string }) {
  return (
    <span class="status-pill status-pill--dot" style={{ background: statusVar(props.state, 'tint'), color: statusVar(props.state, 'ink') }}>
      <i aria-hidden="true" style={{ background: statusVar(props.state) }} />
      {props.label}
    </span>
  );
}

const HALO: Record<VisibleState, string> = {
  idle: 'none',
  working: '0 0 0 6px rgba(227,160,8,0.16)',
  waiting: '0 0 0 6px rgba(238,106,31,0.14)',
  error: '0 0 0 6px rgba(214,48,48,0.16)',
  paused: 'none',
};

/**
 * Agent token: identity tint inside a ring in the state colour. Sizes from DS-Product: 22/24
 * (tables, cards), 32/36 (lists), 46/52 (inspector, floor).
 */
export function AgentAvatar(props: {
  name: string;
  tint: string;
  state?: VisibleState | null;
  size?: number;
  halo?: boolean;
  dim?: boolean;
  title?: string;
  style?: JSX.CSSProperties;
}) {
  const size = () => props.size ?? 32;
  const ring = () => (size() >= 46 ? 3 : size() <= 22 ? 2 : 2);
  const pad = () => (size() <= 22 ? 1 : size() >= 46 ? 3 : 2);
  const font = () => Math.max(9, Math.round(size() * 0.34));
  return (
    <span
      class={`avatar${props.dim ? ' avatar--dim' : ''}`}
      title={props.title}
      aria-hidden={props.title ? undefined : 'true'}
      style={{
        width: `${size()}px`,
        height: `${size()}px`,
        'border-width': `${ring()}px`,
        padding: `${pad()}px`,
        '--ring': props.state ? statusVar(props.state) : 'var(--border-strong)',
        'box-shadow': props.halo && props.state ? HALO[props.state] : undefined,
        ...props.style,
      }}
    >
      <span style={{ background: props.tint, color: tintInk(props.tint), 'font-size': `${font()}px` }}>{initial(props.name)}</span>
    </span>
  );
}

export function AgentToken(props: { agent: Agent; size?: number; halo?: boolean; title?: string }) {
  const v = () => visibleState(props.agent);
  return (
    <AgentAvatar
      name={props.agent.name}
      tint={props.agent.avatar_tint}
      state={v()}
      size={props.size}
      halo={props.halo}
      dim={v() === 'paused'}
      title={props.title}
    />
  );
}

/** A plain circle with an initial (handoff heads, consult bubbles). */
export function Initial(props: { name: string; tint: string; size?: number }) {
  const s = () => props.size ?? 22;
  return (
    <span
      aria-hidden="true"
      style={{
        flex: 'none',
        width: `${s()}px`,
        height: `${s()}px`,
        'border-radius': '999px',
        background: props.tint,
        color: tintInk(props.tint),
        display: 'flex',
        'align-items': 'center',
        'justify-content': 'center',
        'font-size': `${Math.max(9, Math.round(s() * 0.45))}px`,
        'font-weight': 600,
      }}
    >
      {initial(props.name)}
    </span>
  );
}

/** AgentRow (DS-Product): token, name, role, current work, state and cost. */
export function AgentRow(props: {
  agent: Agent;
  role: string;
  activity: string;
  cost?: number;
  selected?: boolean;
  /** Main's team list: a plain dot instead of the pill. */
  compact?: boolean;
  onClick?: () => void;
  dropTarget?: boolean;
  onDragOver?: (e: DragEvent) => void;
  onDragLeave?: (e: DragEvent) => void;
  onDrop?: (e: DragEvent) => void;
}) {
  const v = () => visibleState(props.agent);
  // The name is the row's own text (WCAG 2.5.3: say what you see to click it), plus what only
  // the colour of the compact dot shows, and where the click goes.
  return (
    <button
      type="button"
      class="agent-row"
      aria-current={props.selected ? 'true' : undefined}
      data-drop={props.dropTarget ? 'true' : undefined}
      onClick={() => props.onClick?.()}
      onDragOver={(e) => props.onDragOver?.(e)}
      onDragLeave={(e) => props.onDragLeave?.(e)}
      onDrop={(e) => props.onDrop?.(e)}
      style={props.compact ? { gap: '12px', padding: '10px', 'border-radius': '12px' } : undefined}
    >
      <AgentToken agent={props.agent} size={props.compact ? 36 : 32} />
      <span class="agent-row__main">
        <span class="agent-row__name">
          {props.agent.name} <small>{props.role}</small>
        </span>
        <span class="agent-row__task">{props.activity}</span>
      </span>
      <Show
        when={!props.compact}
        fallback={
          <>
            <span class="visually-hidden">, {stateLabel(v())}</span>
            <span
              aria-hidden="true"
              style={{ flex: 'none', width: '8px', height: '8px', 'border-radius': '999px', background: statusVar(v()) }}
            />
          </>
        }
      >
        <span class="agent-row__side">
          <StatusPill state={v()} />
          <Show when={props.cost !== undefined}>
            <span class="num-mono" style={{ 'font-size': '11.5px', color: 'var(--ink-muted)' }}>
              {money(props.cost)}
            </span>
          </Show>
        </span>
      </Show>
      <span class="visually-hidden">. Show in the inspector</span>
    </button>
  );
}
