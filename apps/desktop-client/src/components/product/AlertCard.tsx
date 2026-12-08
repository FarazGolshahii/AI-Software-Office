import { createSignal, For, Match, Show, Switch } from 'solid-js';
import type { IconName } from '../../design/icons';
import { clock } from '../../lib/format';
import type { OfficeData } from '../../data/state';
import { agentName, shortRole } from '../../stores/selectors';
import type { Alert, AlertAction, DefectReport } from '../../protocol';
import { Checkbox } from '../ui/Selection';
import { DefectBlock } from './Packets';

const SEVERITY: Record<Alert['severity'], { label: string; icon?: IconName; bg: string; fg: string; border: string }> = {
  CRITICAL: { label: 'Critical', icon: 'warning', bg: 'var(--error-tint)', fg: 'var(--error-ink)', border: 'var(--danger-border)' },
  NEEDS_YOU: { label: 'Needs you', bg: 'var(--decision-subtle)', fg: 'var(--decision-ink)', border: 'var(--decision-border)' },
  WARNING: { label: 'Warning', icon: 'bottleneck', bg: 'var(--working-tint)', fg: 'var(--working-ink)', border: 'var(--warning-border)' },
  SECURITY: { label: 'Security', icon: 'shield', bg: 'var(--strong)', fg: 'var(--strong-ink)', border: 'var(--border)' },
  INFO: { label: 'Info', bg: 'var(--action-subtle)', fg: 'var(--action-ink)', border: 'var(--border)' },
};

export function SeverityTag(props: { severity: Alert['severity'] }) {
  const s = () => SEVERITY[props.severity];
  return (
    <span
      class="tag"
      style={{ background: s().bg, color: s().fg, 'font-weight': 700, padding: s().icon ? '0 8px 0 6px' : '0 8px' }}
    >
      <Show when={s().icon}>
        <svg width="12" height="12" viewBox="0 0 24 24" aria-hidden="true" style={{ fill: 'none', stroke: 'currentColor', 'stroke-width': 2.4, 'stroke-linecap': 'round', 'stroke-linejoin': 'round' }}>
          <path d={s().icon === 'warning' ? 'M12 4 2.8 19.5h18.4zM12 10v4M12 17h.01' : s().icon === 'bottleneck' ? 'M4 20h16M7 16V9M12 16V5M17 16v-4' : 'M12 3 5 6v5c0 4.5 3 8.2 7 10 4-1.8 7-5.5 7-10V6z'} />
        </svg>
      </Show>
      {s().label}
    </span>
  );
}

type Details = Record<string, unknown>;

function details(a: Alert): Details {
  return a.details && typeof a.details === 'object' && !Array.isArray(a.details) ? (a.details as Details) : {};
}

function str(v: unknown): string | null {
  return typeof v === 'string' && v ? v : null;
}

function isApprovalType(t: string): boolean {
  return ['PACKAGE_INSTALL', 'COMMAND', 'DELETE_DIR', 'MCP_TOOL', 'QUESTION', 'SPEND_CAP'].includes(t);
}

/** What the card's buttons do; the drawer passes the handler. */
export interface AlertActionRequest {
  alert: Alert;
  action: AlertAction;
  /** "Always allow … on this project" was ticked. */
  always?: boolean;
  /** The button, for anchoring a popover (Reassign). */
  anchor?: HTMLElement;
}

/**
 * One alert card (Alerts drawer, DS-Product ScrumAlert): what happened, why it matters and at
 * most two actions, plus the detail block each type needs.
 */
export function AlertCard(props: {
  alert: Alert;
  data: OfficeData;
  busy?: string | null;
  onAction: (req: AlertActionRequest) => void;
  compact?: boolean;
}) {
  const a = () => props.alert;
  const d = () => details(a());
  const [always, setAlways] = createSignal(false);
  const sev = () => SEVERITY[a().severity];
  const titleId = () => `alert-${a().id}`;
  const defect = () => (d().defect as DefectReport | null | undefined) ?? null;
  const command = () => str(d().command);
  const role = () => str(d().role);
  const roleWord = () => (role() ? shortRole({ role: role()!, title: role()! }) : 'this role');
  // "Mia rejected Ravi’s fix 3 times." (Alerts artboard): the stop itself is spelled out after
  // it, so the message, which says it too, is only the fallback.
  const loopLead = (): string | null => {
    const rework = d().rework;
    if (typeof rework !== 'number' || typeof d().max !== 'number') return null;
    const author = a().agent_id ? (props.data.agents[a().agent_id!]?.name ?? null) : null;
    const work = author ? `${author}’s fix` : (props.data.tasks[a().task_id ?? '']?.key ?? 'the work');
    return `${agentName(props.data, str(d().from), 'QA')} rejected ${work} ${rework === 1 ? 'once' : `${rework} times`}.`;
  };

  const primaryKind = (act: AlertAction): string => {
    switch (act.kind) {
      case 'TAP':
      case 'ANSWER':
      case 'APPROVE':
      case 'RAISE_CAP':
      case 'OPEN_GATE':
      case 'RESUME':
        return 'decision';
      case 'HIRE_HELP':
      case 'HIRE_CLONE':
        return a().severity === 'WARNING' ? 'primary' : 'secondary';
      case 'ASSIGN':
      case 'OPEN_POLICY':
      case 'DENY':
      case 'UNDO_TURN':
        return 'secondary';
      default:
        return 'plain';
    }
  };

  const actions = (): AlertAction[] => {
    const list = [...a().actions];
    // Every failure loop also offers Reassign; warnings and infos can be dismissed.
    if (a().alert_type === 'FAILURE_LOOP' && !list.some((x) => x.kind === 'REASSIGN') && a().task_id) {
      list.push({ kind: 'REASSIGN', label: 'Reassign', payload: { task_id: a().task_id } });
    }
    if ((a().severity === 'WARNING' || a().severity === 'INFO') && !list.some((x) => x.kind === 'DISMISS')) {
      list.push({ kind: 'DISMISS', label: 'Dismiss', payload: null });
    }
    return list;
  };

  return (
    <article
      class="alert-card"
      data-severity={a().severity}
      aria-labelledby={titleId()}
      style={{ 'border-color': sev().border, padding: '12px 14px', gap: '10px' }}
    >
      <div class="alert-card__head">
        <SeverityTag severity={a().severity} />
        <h3 id={titleId()} class="alert-card__title" style={{ margin: 0, 'font-size': '13.5px' }}>
          {a().title}
        </h3>
        <span class="alert-card__time">{clock(a().created_at)}</span>
      </div>

      <Switch>
        <Match when={a().alert_type === 'FAILURE_LOOP'}>
          <p class="alert-card__text" style={{ margin: 0 }}>
            <Show when={loopLead()} fallback={a().message}>
              {(lead) => (
                <>
                  {lead()} Automatic routing stopped at <span class="num-mono" style={{ 'font-size': '11.5px' }}>max_rework_cycles = {String(d().max)}</span>.
                </>
              )}
            </Show>
            <Show when={Array.isArray(d().blocks) && (d().blocks as string[]).length > 0}>
              {' '}Blocks {(d().blocks as string[]).join(' and ')}.
            </Show>
          </p>
          <Show when={defect()}>
            {(df) => <DefectBlock report={df()} from={agentName(props.data, str(d().from), 'QA')} />}
          </Show>
        </Match>
        <Match when={isApprovalType(a().alert_type) && command()}>
          <code
            style={{
              display: 'block',
              padding: '8px 10px',
              'border-radius': '8px',
              background: '#17181C',
              color: '#F4F3EF',
              font: '400 12px/18px var(--font-mono)',
              'overflow-wrap': 'anywhere',
            }}
          >
            {command()}
          </code>
          <p class="alert-card__text" style={{ margin: 0 }}>
            {a().alert_type === 'PACKAGE_INSTALL'
              ? 'The task waits while you decide. If approved, the network opens to the package registry for this one command.'
              : a().alert_type === 'DELETE_DIR'
                ? 'The task waits while you decide. The folder is only deleted if you approve.'
                : 'The task waits while you decide.'}
          </p>
          <Show when={a().alert_type === 'PACKAGE_INSTALL' || a().alert_type === 'COMMAND'}>
            <Checkbox
              decision
              checked={always()}
              onChange={setAlways}
              label={
                a().alert_type === 'PACKAGE_INSTALL'
                  ? `Always allow installs for ${roleWord()} on this project`
                  : `Always allow this command for ${roleWord()} on this project`
              }
              style={{ color: 'var(--ink-secondary)' }}
            />
          </Show>
        </Match>
        <Match when={a().severity === 'SECURITY' || a().alert_type === 'SANDBOX_VIOLATION'}>
          <Show when={command()}>
            <code
              style={{
                display: 'block',
                padding: '8px 10px',
                'border-radius': '8px',
                background: 'var(--surface-subtle)',
                border: '1px solid var(--border)',
                font: '400 12px/18px var(--font-mono)',
                'text-decoration': 'line-through',
                'text-decoration-color': 'var(--error-ink)',
                'overflow-wrap': 'anywhere',
              }}
            >
              {command()}
            </code>
          </Show>
          <p class="alert-card__text" style={{ margin: 0 }}>
            {a().message}
            <Show when={str(d().code)}>
              {' '}(<span class="num-mono" style={{ 'font-size': '11.5px' }}>{str(d().code)}</span>)
            </Show>
            . No process started and no network was opened.
          </p>
        </Match>
        <Match when={true}>
          <p class="alert-card__text" style={{ margin: 0 }}>
            {a().message}
          </p>
        </Match>
      </Switch>

      <Show when={!props.compact && actions().length > 0}>
        <div class="alert-card__actions">
          <For each={actions().slice(0, 3)}>
            {(act) => (
              <button
                type="button"
                class={`btn btn--${primaryKind(act)}`}
                style={{ height: '34px', padding: act.kind === 'DISMISS' || act.kind === 'REASSIGN' ? '0 10px' : '0 12px' }}
                aria-busy={props.busy === act.kind ? 'true' : undefined}
                disabled={!!props.busy}
                onClick={(e) => props.onAction({ alert: a(), action: act, always: always(), anchor: e.currentTarget })}
              >
                <Show when={props.busy === act.kind}>
                  <span class="spin" aria-hidden="true" />
                </Show>
                {act.kind === 'APPROVE' && always() ? 'Always allow' : act.label}
              </button>
            )}
          </For>
        </div>
      </Show>
    </article>
  );
}
