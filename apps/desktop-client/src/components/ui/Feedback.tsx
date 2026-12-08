import { Show, type JSX } from 'solid-js';
import { Icon } from '../../design/Icon';
import type { IconName } from '../../design/icons';

export type TagTone =
  | 'neutral'
  | 'info'
  | 'done'
  | 'idle'
  | 'working'
  | 'waiting'
  | 'error'
  | 'decision'
  | 'paused'
  | 'strong'
  | 'outline';

/** 22 px pill tags (DS-Components "Tags"). */
export function Tag(props: {
  tone?: TagTone;
  size?: 'sm' | 'md';
  mono?: boolean;
  icon?: IconName;
  children: JSX.Element;
  title?: string;
  class?: string;
  style?: JSX.CSSProperties;
}) {
  return (
    <span
      class={`tag tag--${props.tone ?? 'neutral'}${props.size === 'sm' ? ' tag--sm' : ''}${props.mono ? ' tag--mono' : ''} ${props.class ?? ''}`}
      title={props.title}
      style={props.style}
    >
      {props.icon && <Icon name={props.icon} size={16} />}
      {props.children}
    </span>
  );
}

export type NoticeTone = 'neutral' | 'success' | 'info' | 'warning' | 'error' | 'decision';

const NOTICE_ICON: Record<NoticeTone, IconName | 'check'> = {
  neutral: 'info',
  success: 'check',
  info: 'info',
  warning: 'warning',
  error: 'warning',
  decision: 'info',
};

/** Inline notice: an icon and one or two lines. */
export function Notice(props: {
  tone?: NoticeTone;
  icon?: IconName;
  title?: JSX.Element;
  children?: JSX.Element;
  action?: JSX.Element;
  role?: 'status' | 'alert';
  /** Still working it out (a check in flight): `aria-busy`. */
  busy?: boolean;
  class?: string;
  style?: JSX.CSSProperties;
}) {
  const tone = () => props.tone ?? 'neutral';
  const icon = () => props.icon ?? NOTICE_ICON[tone()];
  return (
    <div class={`notice notice--${tone()} ${props.class ?? ''}`} role={props.role} aria-busy={props.busy ? 'true' : undefined} style={props.style}>
      <Show when={icon() === 'check'} fallback={<Icon name={icon() as IconName} size={16} />}>
        <CheckGlyph />
      </Show>
      <div class="notice__body">
        <Show when={props.title}>
          <span class="notice__title">{props.title}</span>
        </Show>
        <Show when={props.children}>
          <span>{props.children}</span>
        </Show>
      </div>
      {props.action}
    </div>
  );
}

export function CheckGlyph(props: { size?: number; color?: string }) {
  return (
    <svg width={props.size ?? 16} height={props.size ?? 16} viewBox="0 0 16 16" aria-hidden="true" style={{ flex: 'none' }}>
      <path
        d="M3.5 8.4 6.4 11.2 12.5 5"
        fill="none"
        stroke={props.color ?? 'currentColor'}
        stroke-width="2"
        stroke-linecap="round"
        stroke-linejoin="round"
      />
    </svg>
  );
}

export type MeterTone = 'running' | 'soft_cap' | 'frozen' | 'neutral' | 'done';

/** 6 px meter: blue running, amber from the soft cap, red at the cap. */
export function Meter(props: { value: number; tone?: MeterTone; thin?: boolean; label?: string; class?: string; style?: JSX.CSSProperties }) {
  const pct = () => Math.max(0, Math.min(1, Number.isFinite(props.value) ? props.value : 0)) * 100;
  return (
    <span
      class={`meter meter--${props.tone ?? 'running'}${props.thin ? ' meter--thin' : ''} ${props.class ?? ''}`}
      role={props.label ? 'meter' : undefined}
      aria-label={props.label}
      aria-valuemin={props.label ? 0 : undefined}
      aria-valuemax={props.label ? 100 : undefined}
      aria-valuenow={props.label ? Math.round(pct()) : undefined}
      aria-hidden={props.label ? undefined : 'true'}
      style={props.style}
    >
      <span style={{ width: `${pct()}%` }} />
    </span>
  );
}

/** Dashed empty state with an icon, a title and one line. */
export function EmptyState(props: {
  icon?: IconName;
  title: JSX.Element;
  children?: JSX.Element;
  action?: JSX.Element;
  class?: string;
  style?: JSX.CSSProperties;
}) {
  return (
    <div class={`empty ${props.class ?? ''}`} style={props.style}>
      <Show when={props.icon}>
        <Icon name={props.icon!} size={24} />
      </Show>
      <span class="empty__title">{props.title}</span>
      <Show when={props.children}>
        <span class="empty__text">{props.children}</span>
      </Show>
      {props.action}
    </div>
  );
}

export function Skeleton(props: { width?: string; height?: string; style?: JSX.CSSProperties }) {
  return <span class="skeleton" aria-hidden="true" style={{ width: props.width ?? '100%', height: props.height ?? '14px', ...props.style }} />;
}

/** A dot in a colour, for legends and columns. */
export function Dot(props: { color: string; size?: number }) {
  return (
    <span
      aria-hidden="true"
      style={{
        display: 'inline-block',
        width: `${props.size ?? 8}px`,
        height: `${props.size ?? 8}px`,
        'border-radius': '999px',
        background: props.color,
        flex: 'none',
      }}
    />
  );
}
