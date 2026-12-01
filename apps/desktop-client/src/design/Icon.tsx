import { ICONS, ROLE_GLYPHS, type IconName, type RoleKey } from './icons';
import { STATUS, statusVar, type VisibleState } from './status';

/** Interface icon (DS-Icons): 16 px inline, 20 px in rows, 24 px in toolbars. Takes the colour of its label. */
export function Icon(props: { name: IconName; size?: 16 | 20 | 24; label?: string }) {
  const size = () => props.size ?? 16;
  const def = () => ICONS[props.name];
  return (
    <svg
      width={size()}
      height={size()}
      viewBox="0 0 24 24"
      role={props.label ? 'img' : undefined}
      aria-label={props.label}
      aria-hidden={props.label ? undefined : 'true'}
      fill={def().filled ? 'currentColor' : 'none'}
      stroke="currentColor"
      stroke-width={size() === 16 ? 2 : 1.75}
      stroke-linecap="round"
      stroke-linejoin="round"
    >
      <path d={def().d} />
    </svg>
  );
}

/** Role glyph on its avatar tint (DS-Icons, "Role glyphs"). */
export function RoleBadge(props: { role: RoleKey; size?: number }) {
  const glyph = () => ROLE_GLYPHS[props.role];
  const size = () => props.size ?? 40;
  return (
    <span
      style={{
        display: 'inline-flex',
        'align-items': 'center',
        'justify-content': 'center',
        width: `${size()}px`,
        height: `${size()}px`,
        'border-radius': 'var(--radius-full)',
        background: glyph().tint,
        flex: 'none',
      }}
    >
      <svg
        width={size() / 2}
        height={size() / 2}
        viewBox="0 0 24 24"
        aria-hidden="true"
        fill="none"
        stroke={glyph().ink}
        stroke-width={1.75}
        stroke-linecap="round"
        stroke-linejoin="round"
      >
        <path d={glyph().d} />
      </svg>
    </span>
  );
}

/** Status glyph on a 12 px grid: a filled circle in the state colour with the state's mark. */
export function StatusGlyph(props: { state: VisibleState; size?: number }) {
  return (
    <svg width={props.size ?? 16} height={props.size ?? 16} viewBox="0 0 12 12" aria-hidden="true">
      <circle cx="6" cy="6" r="6" fill={statusVar(props.state)} />
      <path
        d={STATUS[props.state].glyph}
        fill="none"
        stroke={statusVar(props.state, 'glyph')}
        stroke-width="1.7"
        stroke-linecap="round"
        stroke-linejoin="round"
      />
    </svg>
  );
}

/** Status pill: glyph + word on the state's tint (DS-Color status table). */
export function StatusPill(props: { state: VisibleState; label?: string }) {
  return (
    <span
      style={{
        display: 'inline-flex',
        'align-items': 'center',
        gap: '4px',
        height: '22px',
        padding: '0 8px 0 3px',
        'border-radius': 'var(--radius-full)',
        background: statusVar(props.state, 'tint'),
        color: statusVar(props.state, 'ink'),
        'font-size': '11.5px',
        'font-weight': 600,
        'white-space': 'nowrap',
      }}
    >
      <StatusGlyph state={props.state} />
      {props.label ?? STATUS[props.state].label}
    </span>
  );
}
