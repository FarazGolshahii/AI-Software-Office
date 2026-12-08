import { Show, type JSX } from 'solid-js';
import { statusVar, type VisibleState } from '../../design/status';
import type { TagTone } from '../ui/Feedback';
import { elapsed, initial, money } from '../../lib/format';
import type { OfficeData } from '../../data/state';
import { openBlockers, priorityLabel, shortRole, taskOwner, tintInk, visibleState } from '../../stores/selectors';
import type { Agent, Task } from '../../protocol';

export function PriorityChip(props: { priority: number }) {
  const p = () => priorityLabel(props.priority);
  return (
    <span class={`pri pri--${p()}`} title={`Priority ${p()}`}>
      {p()}
    </span>
  );
}

export interface TaskCardModel {
  task: Task;
  owner: Agent | null;
  who: string;
  ring: VisibleState | null;
  tag: { label: string; tone: TagTone } | null;
  /** Ticking time label, if the task is being worked on. */
  since: number | null;
  cost: string;
  link: { label: string; action: 'inspect' | 'defect' | 'gate' | 'tap' } | null;
  tone: 'default' | 'error' | 'decision';
  muted: boolean;
}

/** Everything a card shows, from the state (Kanban artboard rules). */
export function taskCardModel(d: OfficeData, t: Task, maxRework: number): TaskCardModel {
  const assignee = t.assigned_agent_id ? (d.agents[t.assigned_agent_id] ?? null) : null;
  // In review the assignee is the reviewer, once one picks the task up, and the author is who sent
  // it there. The card stays the author's: "Ravi → Mia" with Ravi's avatar (Kanban artboard).
  const reviewing = t.status === 'IN_REVIEW' && t.holder_role !== t.assigned_role;
  const owner = taskOwner(d, t);
  const ring = owner ? visibleState(owner) : null;
  const roleWord = owner ? shortRole(owner) : shortRole({ role: t.assigned_role, title: t.assigned_role });
  let who = owner ? `${owner.name} · ${roleWord}` : `${roleWord} · unassigned`;
  let tag: TaskCardModel['tag'] = null;
  let link: TaskCardModel['link'] = null;
  let since: number | null = null;
  let tone: TaskCardModel['tone'] = 'default';
  const reviewer = reviewing
    ? (assignee?.role === t.holder_role ? assignee : undefined) ??
      Object.values(d.agents).find((a) => a.role === t.holder_role && a.current_task_id === t.id) ??
      Object.values(d.agents).find((a) => a.role === t.holder_role)
    : undefined;
  if (t.kind === 'GATE') {
    who = 'You · approval gate';
    if (t.status !== 'DONE') {
      const waiting = Object.values(d.approvals).some((a) => a.task_id === t.id);
      tag = waiting ? { label: 'Needs you', tone: 'decision' } : { label: 'Your gate', tone: 'decision' };
      if (waiting) {
        link = { label: 'Review the gate', action: 'gate' };
        tone = 'decision';
      }
    }
  } else
    switch (t.status) {
      case 'ASSIGNED':
      case 'EXECUTING':
        since = t.started_at;
        if (owner && visibleState(owner) === 'working') {
          tag = { label: 'Streaming', tone: 'working' };
          link = { label: `Inspect ${owner.name}’s desk`, action: 'inspect' };
        } else if (owner?.frozen_reason === 'BENCHED') tag = { label: 'Benched', tone: 'paused' };
        break;
      case 'PAUSED_HITL':
        since = t.started_at;
        tag = { label: 'Needs you', tone: 'decision' };
        tone = 'decision';
        if (owner) link = { label: `Talk to ${owner.name}`, action: 'tap' };
        break;
      case 'REJECTED_REWORK':
        since = t.started_at;
        tag = { label: `Rework ${t.rework_count}/${maxRework}`, tone: 'error' };
        break;
      case 'IN_REVIEW': {
        const inQa = !!reviewer && reviewer.current_task_id === t.id;
        // The clock runs while a reviewer has it; a task queued for QA has none (Kanban artboard:
        // TSK-109 "In QA · 01:05", TSK-110 "Queued for QA").
        if (inQa) since = t.updated_at;
        if (reviewer && owner) who = `${owner.name} → ${reviewer.name}`;
        else if (reviewer) who = `${roleWord} → ${reviewer.name}`;
        tag = inQa ? { label: 'In QA', tone: 'info' } : { label: 'Queued for QA', tone: 'neutral' };
        break;
      }
      case 'BLOCKED':
        if (t.rework_count > 0) {
          tag = { label: `Rework ${t.rework_count}/${maxRework}`, tone: 'error' };
          link = { label: 'Review defect report', action: 'defect' };
          tone = 'error';
        } else {
          const b = openBlockers(d, t);
          tag = b.length ? { label: `Waiting on ${b[0].key.replace(/^TSK-/, '')}`, tone: 'waiting' } : { label: 'Blocked', tone: 'error' };
        }
        break;
      case 'READY':
        if (owner?.frozen_reason === 'BENCHED') tag = { label: 'Benched', tone: 'paused' };
        else if (owner && owner.current_task_id && owner.current_task_id !== t.id) tag = { label: 'Queued', tone: 'neutral' };
        break;
      case 'BACKLOG': {
        const b = openBlockers(d, t);
        if (owner?.frozen_reason === 'BENCHED') tag = { label: 'Benched', tone: 'paused' };
        else if (b.length === 1) tag = { label: `Waiting on ${b[0].key.replace(/^TSK-/, '')}`, tone: 'waiting' };
        else if (b.length > 1) tag = { label: `${b.length} deps`, tone: 'neutral' };
        break;
      }
      default:
        break;
    }
  const started = t.spent_usd > 0 || t.started_at != null || (owner != null && t.status !== 'READY' && t.status !== 'BACKLOG');
  return {
    task: t,
    owner,
    who,
    ring,
    tag,
    since,
    cost: started ? money(t.spent_usd) : '—',
    link,
    tone,
    muted: t.status === 'DONE',
  };
}

const TAG_STYLE: Record<TagTone, [string, string]> = {
  neutral: ['var(--canvas)', 'var(--ink-secondary)'],
  info: ['var(--action-subtle)', 'var(--action-ink)'],
  done: ['var(--idle-tint)', 'var(--idle-ink)'],
  idle: ['var(--idle-tint)', 'var(--idle-ink)'],
  working: ['var(--working-tint)', 'var(--working-ink)'],
  waiting: ['var(--waiting-tint)', 'var(--waiting-ink)'],
  error: ['var(--error-tint)', 'var(--error-ink)'],
  decision: ['var(--decision-subtle)', 'var(--decision-ink)'],
  paused: ['var(--paused-tint)', 'var(--paused-ink)'],
  strong: ['var(--strong)', 'var(--strong-ink)'],
  outline: ['var(--surface)', 'var(--ink-secondary)'],
};

/** TaskCard (Kanban, DS-Product): ID, priority, one tag, title, owner, time and cost. */
export function TaskCard(props: {
  model: TaskCardModel;
  now: number;
  onOpen?: () => void;
  onLink?: (action: NonNullable<TaskCardModel['link']>['action']) => void;
  draggable?: boolean;
  dragging?: boolean;
  grabbed?: boolean;
  describedBy?: string;
  ref?: (el: HTMLElement) => void;
  onDragStart?: (e: DragEvent) => void;
  onDragEnd?: (e: DragEvent) => void;
  onKeyDown?: (e: KeyboardEvent) => void;
  style?: JSX.CSSProperties;
}) {
  const m = () => props.model;
  const t = () => m().task;
  return (
    <article
      ref={props.ref}
      class="task-card"
      tabIndex={0}
      draggable={props.draggable}
      data-tone={m().tone}
      data-dim={m().muted ? 'true' : 'false'}
      data-dragging={props.dragging ? 'true' : 'false'}
      data-grabbed={props.grabbed ? 'true' : 'false'}
      data-task-id={t().id}
      aria-roledescription="Draggable task card"
      aria-label={`${t().key}, ${priorityLabel(t().priority)}, ${t().title}. ${m().who}${m().tag ? `. ${m().tag!.label}` : ''}`}
      aria-describedby={props.describedBy}
      onDragStart={(e) => props.onDragStart?.(e)}
      onDragEnd={(e) => props.onDragEnd?.(e)}
      onKeyDown={(e) => props.onKeyDown?.(e)}
      onDblClick={() => props.onOpen?.()}
      style={props.style}
    >
      <div class="task-card__top">
        <a
          class="task-card__id"
          href={`#/board?task=${encodeURIComponent(t().id)}`}
          onClick={(e) => {
            e.preventDefault();
            props.onOpen?.();
          }}
          draggable={false}
        >
          {t().key}
        </a>
        <PriorityChip priority={t().priority} />
        <span class="grow" />
        <Show when={m().tag}>
          {(tag) => (
            <span class="tag tag--sm" style={{ background: TAG_STYLE[tag().tone][0], color: TAG_STYLE[tag().tone][1] }}>
              {tag().label}
            </span>
          )}
        </Show>
      </div>
      <h3 class="task-card__title" style={{ margin: 0 }}>
        {t().title}
      </h3>
      <div class="task-card__owner">
        <span
          aria-hidden="true"
          style={{
            flex: 'none',
            width: '22px',
            height: '22px',
            'box-sizing': 'border-box',
            'border-radius': '999px',
            border: `2px solid ${m().ring ? statusVar(m().ring!) : '#BDB8AC'}`,
            display: 'flex',
            'align-items': 'center',
            'justify-content': 'center',
            background: m().owner?.avatar_tint ?? 'var(--surface)',
            color: m().owner ? tintInk(m().owner!.avatar_tint) : 'var(--ink-muted)',
            'font-size': '10px',
            'font-weight': 600,
          }}
        >
          {m().owner ? initial(m().owner!.name) : '?'}
        </span>
        <span class="task-card__who">{m().who}</span>
        <Show when={m().since != null && !m().muted}>
          <span class="task-card__meta">{elapsed(Math.max(0, props.now - (m().since ?? props.now)))}</span>
        </Show>
        <span class="task-card__meta" style={{ color: 'var(--ink)' }}>
          {m().cost}
        </span>
      </div>
      <Show when={m().link}>
        {(link) => (
          <button
            type="button"
            class="link"
            style={{ 'align-self': 'flex-start', 'font-size': '12px', 'font-weight': 600 }}
            onClick={() => props.onLink?.(link().action)}
          >
            {link().label}
          </button>
        )}
      </Show>
    </article>
  );
}
