import { useNavigate, useSearchParams } from '@solidjs/router';
import { createEffect, createMemo, createSignal, For, on, onCleanup, Show } from 'solid-js';
import { hashHref, ROUTES, useOverlays } from '../../components/shell/nav';
import { WaitForOffice } from '../../components/shell/Wait';
import { AgentAvatar } from '../../components/product/Agent';
import { AgentPicker } from '../../components/product/AgentPicker';
import { TaskCard, taskCardModel } from '../../components/product/Task';
import { Button } from '../../components/ui/Button';
import { EmptyState, Notice } from '../../components/ui/Feedback';
import { SearchInput, Select } from '../../components/ui/Field';
import { Icon } from '../../design/Icon';
import type { IconName } from '../../design/icons';
import type { BoardColumn } from '../../design/status';
import { listJoin, plural } from '../../lib/format';
import { rankBetween } from '../../lib/rank';
import type { Agent, Alert, Task, TaskStatus } from '../../protocol';
import { now, office, request } from '../../stores/office';
import {
  agentsInOrder,
  alertsInOrder,
  boardColumn,
  canAssignByDrop,
  compareTasks,
  isScrumMaster,
  legalTargets,
  openBlockers,
  priorityLabel,
  shortRole,
  taskCounts,
  taskOwner,
  visibleState,
} from '../../stores/selectors';
import { reducedMotion, toast, toastError } from '../../stores/ui';
import { useAlertActions } from '../alerts/useAlertActions';
import './board.css';

export const COLUMNS: readonly { key: BoardColumn; label: string; dot: string }[] = [
  { key: 'backlog', label: 'Backlog', dot: 'var(--col-backlog)' },
  { key: 'ready', label: 'Ready', dot: 'var(--col-ready)' },
  { key: 'in_progress', label: 'In progress', dot: 'var(--col-progress)' },
  { key: 'in_review', label: 'In review / QA', dot: 'var(--col-review)' },
  { key: 'blocked', label: 'Blocked', dot: 'var(--col-blocked)' },
  { key: 'done', label: 'Done', dot: 'var(--col-done)' },
];
const LABEL = Object.fromEntries(COLUMNS.map((c) => [c.key, c.label])) as Record<BoardColumn, string>;
const DONE_PREVIEW = 8;
const MOTION_MS = 220;

/** Alert types Sam raises about the board (advisories row). */
const BOARD_ALERTS = new Set(['FAILURE_LOOP', 'BOTTLENECK', 'IDLE_STARVATION', 'QUESTION']);
const ADVISORY_ICON: Record<string, IconName> = {
  FAILURE_LOOP: 'warning',
  BOTTLENECK: 'bottleneck',
  IDLE_STARVATION: 'clock',
  QUESTION: 'ask',
};

/** The top three open alerts that concern the board. */
export function boardAdvisories(alerts: readonly Alert[]): Alert[] {
  return alerts
    .filter((a) => BOARD_ALERTS.has(a.alert_type) || (!!a.task_id && a.severity !== 'SECURITY' && !a.alert_type.startsWith('BUDGET')))
    .slice(0, 3);
}

function advisoryTone(a: Alert): 'error' | 'warning' | 'decision' | 'info' {
  switch (a.severity) {
    case 'CRITICAL':
    case 'SECURITY':
      return 'error';
    case 'WARNING':
      return 'warning';
    case 'NEEDS_YOU':
      return 'decision';
    default:
      return 'info';
  }
}

/** Why a card cannot land in a column (shown in the column while dragging). */
export function closedReason(t: Task, col: BoardColumn, blockers: readonly Task[]): string {
  switch (col) {
    case 'done':
      return t.kind === 'GATE' ? 'Approve the gate to finish it' : 'QA moves cards to Done';
    case 'in_review':
      return 'Authors hand cards to review';
    case 'blocked':
      return 'Sam blocks cards that cannot go on';
    case 'backlog':
      return 'Cards do not go back to Backlog';
    case 'ready':
      return blockers.length ? `Waits on ${listJoin(blockers.map((b) => b.key))}` : 'Drop it on In progress instead';
    default:
      return 'Not from here';
  }
}

/** The status the engine gives a work card when it is assigned (commands.rs `assign`). */
export function statusAfterAssign(t: Task, blockersOpen: boolean, agentIdle: boolean): TaskStatus {
  switch (t.status) {
    case 'BLOCKED':
    case 'PAUSED_HITL':
    case 'EXECUTING':
    case 'ASSIGNED':
      return t.holder_role === t.assigned_role ? 'ASSIGNED' : t.status;
    case 'BACKLOG':
    case 'READY':
      if (blockersOpen) return t.status;
      // The scheduler starts the card at once when the agent is free.
      return agentIdle ? 'ASSIGNED' : 'READY';
    default:
      return t.status;
  }
}

type Columns = Record<BoardColumn, Task[]>;
type Spot = { col: BoardColumn; index: number };
type Drag = { id: string; from: BoardColumn; via: 'mouse' | 'keyboard' };

function emptyColumns(): Columns {
  return { backlog: [], ready: [], in_progress: [], in_review: [], blocked: [], done: [] };
}

/** Sprint board (Kanban artboard, plan P2.12). */
export default function Board() {
  return (
    <WaitForOffice needProject>
      <BoardPage />
    </WaitForOffice>
  );
}

function BoardPage() {
  const overlays = useOverlays();
  const navigate = useNavigate();
  const actions = useAlertActions();
  const [params, setParams] = useSearchParams<{ role?: string; pri?: string; q?: string; task?: string }>();
  const maxRework = () => office.settings?.max_rework_cycles ?? 3;

  // ------------------------------------------------------------------ filters
  const role = () => params.role ?? '';
  const pri = () => params.pri ?? '';
  const term = () => (params.q ?? '').trim().toLowerCase();
  const filtering = () => !!(role() || pri() || term());
  const setFilter = (key: 'role' | 'pri' | 'q', value: string) => setParams({ [key]: value || undefined }, { replace: true });

  // The work, and a gate only while it waits for you: a passed gate is history, kept by the gate
  // review and the delivery report (the Kanban artboard's Done column has none).
  const all = createMemo(() => Object.values(office.tasks).filter((t) => t.kind === 'WORK' || t.status !== 'DONE'));
  const roles = createMemo(() => {
    const seen = new Map<string, string>();
    for (const t of all()) {
      if (seen.has(t.assigned_role)) continue;
      seen.set(t.assigned_role, t.assigned_role === 'CEO' ? 'You (gates)' : shortRole({ role: t.assigned_role, title: t.assigned_role }));
    }
    return [...seen.entries()].sort((a, b) => a[1].localeCompare(b[1]));
  });
  const matches = (t: Task) => {
    if (role() && t.assigned_role !== role()) return false;
    if (pri() && priorityLabel(t.priority) !== pri()) return false;
    const q = term();
    if (q) {
      // Its owner and whoever holds it now (QA, in review).
      const holder = t.assigned_agent_id ? (office.agents[t.assigned_agent_id]?.name ?? '') : '';
      const owner = taskOwner(office, t)?.name ?? '';
      if (!`${t.key} ${t.title} ${t.description} ${owner} ${holder}`.toLowerCase().includes(q)) return false;
    }
    return true;
  };

  /** The board as the engine has it (filtered, ranked; Done newest first). */
  const columns = createMemo<Columns>(() => {
    const by = emptyColumns();
    for (const t of all()) if (matches(t)) by[boardColumn(t)].push(t);
    for (const c of COLUMNS) {
      if (c.key === 'done') by.done.sort((a, b) => (b.completed_at ?? 0) - (a.completed_at ?? 0) || b.seq - a.seq);
      else by[c.key].sort(compareTasks);
    }
    return by;
  });
  // Counted as the floor counts them, work only: "17 tasks · 6 done" (Appendix D).
  const counts = createMemo(() => taskCounts(office));
  const total = () => counts().total;
  const doneCount = () => counts().done;
  const shownCount = () => COLUMNS.reduce((n, c) => n + columns()[c.key].length, 0);

  // ------------------------------------------------------------------ drag state
  const [drag, setDrag] = createSignal<Drag | null>(null);
  const [over, setOver] = createSignal<Spot | null>(null);
  const [overAgent, setOverAgent] = createSignal<string | null>(null);
  const [picker, setPicker] = createSignal<{ anchor: HTMLElement; task: Task; spot: Spot } | null>(null);
  const [announce, setAnnounce] = createSignal('');
  const [flash, setFlash] = createSignal<string | null>(null);
  const [showAllDone, setShowAllDone] = createSignal(false);
  let boardEl: HTMLDivElement | undefined;
  const heads: Partial<Record<BoardColumn, HTMLElement>> = {};

  const dragTask = () => {
    const d = drag();
    return d ? office.tasks[d.id] : undefined;
  };
  const targets = createMemo(() => {
    const t = dragTask();
    return t ? legalTargets(office, t) : [];
  });
  const canDropIn = (col: BoardColumn) => {
    const d = drag();
    if (!d) return false;
    return col === d.from ? col !== 'done' : targets().includes(col);
  };
  /** A column's cards without the one being moved. */
  const without = (col: BoardColumn) => columns()[col].filter((t) => t.id !== drag()?.id);

  /** What the columns show: a keyboard move previews the card at its new place. */
  const view = createMemo<Columns>(() => {
    const base = columns();
    const d = drag();
    const o = over();
    if (!d || d.via !== 'keyboard' || !o) return base;
    const t = office.tasks[d.id];
    if (!t) return base;
    const out = emptyColumns();
    for (const c of COLUMNS) out[c.key] = base[c.key].filter((x) => x.id !== d.id);
    out[o.col] = [...out[o.col].slice(0, o.index), t, ...out[o.col].slice(o.index)];
    return out;
  });

  const draggable = (t: Task) => t.kind === 'WORK' && t.status !== 'DONE';
  const idleAgents = createMemo(() =>
    agentsInOrder(office).filter((a) => !isScrumMaster(a) && visibleState(a) === 'idle' && !a.frozen_reason),
  );

  const reset = () => {
    setDrag(null);
    setOver(null);
    setOverAgent(null);
  };

  const focusCard = (id: string) =>
    queueMicrotask(() => boardEl?.querySelector<HTMLElement>(`[data-task-id="${CSS.escape(id)}"]`)?.focus());

  // ------------------------------------------------------------------ commands
  const reorder = (t: Task, spot: Spot) => {
    const list = columns()[spot.col].filter((x) => x.id !== t.id);
    const after = list[spot.index - 1] ?? null;
    const before = list[spot.index] ?? null;
    const home = columns()[spot.col];
    const i = home.findIndex((x) => x.id === t.id);
    if ((home[i - 1]?.id ?? null) === (after?.id ?? null) && (home[i + 1]?.id ?? null) === (before?.id ?? null)) return;
    const rank = rankBetween(after?.board_rank ?? null, before?.board_rank ?? null);
    request(
      { type: 'ReorderTask', task_id: t.id, before: before?.id ?? null, after: after?.id ?? null },
      {
        optimistic: (d) => {
          const x = d.tasks[t.id];
          if (x) x.board_rank = rank;
        },
      },
    ).catch((e) => toastError(e, `${t.key} did not move`));
    setAnnounce(`${t.key} is now ${spot.index + 1} of ${list.length + 1} in ${LABEL[spot.col]}.`);
  };

  const assign = async (t: Task, agent: Agent, spot: Spot | null) => {
    const blockersOpen = openBlockers(office, t).length > 0;
    const idle = visibleState(agent) === 'idle' && !agent.current_task_id;
    const status = statusAfterAssign(t, blockersOpen, idle);
    let after: Task | null = null;
    let before: Task | null = null;
    if (spot) {
      const list = columns()[spot.col].filter((x) => x.id !== t.id);
      after = list[spot.index - 1] ?? null;
      before = list[spot.index] ?? null;
    }
    const rank = spot ? rankBetween(after?.board_rank ?? null, before?.board_rank ?? null) : null;
    const reassign = !!t.assigned_agent_id && t.assigned_agent_id !== agent.id;
    try {
      await request(
        { type: reassign ? 'ReassignTask' : 'AssignTaskManually', task_id: t.id, agent_id: agent.id },
        {
          optimistic: (d) => {
            const x = d.tasks[t.id];
            if (!x) return;
            x.assigned_agent_id = agent.id;
            x.status = status;
            if (rank) x.board_rank = rank;
          },
        },
      );
      if (spot) void request({ type: 'ReorderTask', task_id: t.id, before: before?.id ?? null, after: after?.id ?? null }).catch(() => undefined);
      if (blockersOpen) toast(`${t.key} is lined up for ${agent.name}. It starts when ${listJoin(openBlockers(office, t).map((b) => b.key))} is done.`);
      else if (!idle) toast(`${t.key} is queued for ${agent.name}, who is busy right now.`);
      else toast(`${t.key} went to ${agent.name}.`);
      setAnnounce(`${t.key} assigned to ${agent.name}.`);
    } catch (e) {
      toastError(e, `${t.key} was not assigned`);
    }
  };

  /** Ends a move: reorder in place, or assign when the card changes column. */
  const finish = (spot: Spot | null) => {
    const d = drag();
    const t = dragTask();
    reset();
    if (!d || !t || !spot) return;
    if (spot.col === d.from) {
      reorder(t, spot);
      return;
    }
    if (!legalTargets(office, t).includes(spot.col)) {
      toast(`${t.key}: ${closedReason(t, spot.col, openBlockers(office, t))}.`);
      return;
    }
    const owner = t.assigned_agent_id ? office.agents[t.assigned_agent_id] : undefined;
    if (spot.col === 'ready' && owner) {
      void assign(t, owner, spot);
      return;
    }
    const anchor = heads[spot.col];
    if (anchor) setPicker({ anchor, task: t, spot });
  };

  const open = (t: Task) => {
    if (t.kind === 'GATE') navigate(ROUTES.gate(t.id));
    else if (t.assigned_agent_id && office.agents[t.assigned_agent_id]) overlays.inspect(t.assigned_agent_id);
    else setParams({ task: t.id }, { replace: true });
  };

  const onLink = (t: Task, action: 'inspect' | 'defect' | 'gate' | 'tap') => {
    const owner = t.assigned_agent_id;
    switch (action) {
      case 'gate':
        navigate(ROUTES.gate(t.id));
        return;
      case 'tap':
        if (owner) overlays.tap(owner);
        return;
      case 'defect': {
        const alert = Object.values(office.alerts).find((a) => a.task_id === t.id && a.alert_type === 'FAILURE_LOOP');
        if (alert) overlays.openPanel('alerts', { alert: alert.id });
        else if (owner) overlays.openPanel('inspect', { agent: owner, tab: 'history' });
        return;
      }
      default:
        if (owner) overlays.inspect(owner);
    }
  };

  // ------------------------------------------------------------------ mouse
  const onCardDragStart = (t: Task, e: DragEvent) => {
    if (!draggable(t) || !e.dataTransfer) {
      e.preventDefault();
      return;
    }
    e.dataTransfer.setData('application/x-office-task', t.id);
    e.dataTransfer.setData('text/plain', `${t.key} ${t.title}`);
    e.dataTransfer.effectAllowed = 'move';
    const from = boardColumn(t);
    // After the browser has taken the drag image, so the image is not dimmed.
    requestAnimationFrame(() => setDrag({ id: t.id, from, via: 'mouse' }));
  };

  const onColumnDragOver = (col: BoardColumn, list: HTMLElement, e: DragEvent) => {
    if (!canDropIn(col)) {
      if (over()?.col === col) setOver(null);
      return;
    }
    e.preventDefault();
    if (e.dataTransfer) e.dataTransfer.dropEffect = 'move';
    const slots = [...list.querySelectorAll<HTMLElement>('[data-slot-id]')].filter((el) => el.dataset.slotId !== drag()?.id);
    let index = slots.length;
    for (let i = 0; i < slots.length; i++) {
      const r = slots[i].getBoundingClientRect();
      if (e.clientY < r.top + r.height / 2) {
        index = i;
        break;
      }
    }
    const o = over();
    if (!o || o.col !== col || o.index !== index) setOver({ col, index });
  };

  const onColumnDragLeave = (col: BoardColumn, e: DragEvent) => {
    const to = e.relatedTarget as Node | null;
    if (to && (e.currentTarget as HTMLElement).contains(to)) return;
    if (over()?.col === col) setOver(null);
  };

  const onAgentDrop = (agent: Agent, e: DragEvent) => {
    e.preventDefault();
    const t = dragTask();
    reset();
    if (t && canAssignByDrop(t)) void assign(t, agent, null);
  };

  // ------------------------------------------------------------------ keyboard
  const allowedColumns = () => {
    const d = drag();
    if (!d) return [];
    return COLUMNS.map((c) => c.key).filter((c) => (c === d.from ? c !== 'done' : targets().includes(c)));
  };

  const spotText = (t: Task, spot: Spot) => {
    const n = without(spot.col).length + 1;
    return `${t.key}, ${LABEL[spot.col]}, ${spot.index + 1} of ${n}.`;
  };

  const onCardKey = (t: Task, e: KeyboardEvent) => {
    if (e.target !== e.currentTarget) return;
    const d = drag();
    if (d && d.via === 'keyboard' && d.id === t.id) {
      const o = over() ?? { col: d.from, index: 0 };
      switch (e.key) {
        case ' ':
        case 'Enter':
          e.preventDefault();
          finish(o);
          focusCard(t.id);
          return;
        case 'Escape':
          e.preventDefault();
          reset();
          setAnnounce(`Move cancelled. ${t.key} stays in ${LABEL[d.from]}.`);
          focusCard(t.id);
          return;
        case 'ArrowUp':
        case 'ArrowDown': {
          e.preventDefault();
          const n = without(o.col).length;
          const index = Math.max(0, Math.min(n, o.index + (e.key === 'ArrowUp' ? -1 : 1)));
          setOver({ col: o.col, index });
          setAnnounce(spotText(t, { col: o.col, index }));
          focusCard(t.id);
          return;
        }
        case 'ArrowLeft':
        case 'ArrowRight': {
          e.preventDefault();
          const cols = allowedColumns();
          const next = cols[cols.indexOf(o.col) + (e.key === 'ArrowLeft' ? -1 : 1)];
          if (!next) {
            setAnnounce(`${t.key} cannot move further ${e.key === 'ArrowLeft' ? 'left' : 'right'}.`);
            return;
          }
          const spot = { col: next, index: Math.min(o.index, without(next).length) };
          setOver(spot);
          setAnnounce(spotText(t, spot));
          focusCard(t.id);
          return;
        }
        case 'Tab':
          reset();
          setAnnounce(`Move cancelled. ${t.key} stays in ${LABEL[d.from]}.`);
          return;
        default:
          return;
      }
    }
    if (d) return;
    if (e.key === ' ') {
      e.preventDefault();
      if (!draggable(t)) {
        setAnnounce(t.kind === 'GATE' ? `${t.key} is an approval gate. Press Enter to review it.` : `${t.key} is done and stays put.`);
        return;
      }
      const from = boardColumn(t);
      setDrag({ id: t.id, from, via: 'keyboard' });
      setOver({ col: from, index: Math.max(0, columns()[from].findIndex((x) => x.id === t.id)) });
      const moves = allowedColumns().filter((c) => c !== from);
      setAnnounce(
        `Picked up ${t.key}. Up and down reorder it${moves.length ? `, left and right move it to ${listJoin(moves.map((c) => LABEL[c]), 'or')}` : ''}. Space drops it, Escape cancels.`,
      );
    } else if (e.key === 'Enter') {
      e.preventDefault();
      open(t);
    }
  };

  // A click anywhere else drops a keyboard move.
  createEffect(() => {
    if (drag()?.via !== 'keyboard') return;
    const onDown = (e: PointerEvent) => {
      const el = (e.target as HTMLElement | null)?.closest('[data-task-id]') as HTMLElement | null;
      if (el?.dataset.taskId === drag()?.id) return;
      reset();
    };
    document.addEventListener('pointerdown', onDown, true);
    onCleanup(() => document.removeEventListener('pointerdown', onDown, true));
  });

  // ------------------------------------------------------------------ motion (FLIP, 220 ms)
  let last = new Map<string, { x: number; y: number }>();
  const measure = () => {
    const next = new Map<string, { x: number; y: number }>();
    if (!boardEl) return next;
    const base = boardEl.getBoundingClientRect();
    for (const el of boardEl.querySelectorAll<HTMLElement>('[data-task-id]')) {
      const r = el.getBoundingClientRect();
      next.set(el.dataset.taskId!, { x: r.left - base.left, y: r.top - base.top });
    }
    return next;
  };
  createEffect(
    on(view, () => {
      const next = measure();
      if (!reducedMotion() && last.size && boardEl) {
        for (const [id, p] of next) {
          const q = last.get(id);
          if (!q) continue;
          const dx = q.x - p.x;
          const dy = q.y - p.y;
          if (Math.abs(dx) < 1 && Math.abs(dy) < 1) continue;
          boardEl
            .querySelector<HTMLElement>(`[data-task-id="${CSS.escape(id)}"]`)
            ?.animate([{ transform: `translate(${dx}px, ${dy}px)` }, { transform: 'none' }], {
              duration: MOTION_MS,
              easing: 'cubic-bezier(0.2, 0, 0, 1)',
            });
        }
      }
      last = next;
    }),
  );
  createEffect(() => {
    if (!boardEl || typeof ResizeObserver === 'undefined') return;
    const ro = new ResizeObserver(() => (last = measure()));
    ro.observe(boardEl);
    onCleanup(() => ro.disconnect());
  });

  // ------------------------------------------------------------------ ?task= deep link
  createEffect(
    on(
      () => [params.task, all().length] as const,
      ([id]) => {
        if (!id || !office.tasks[id]) return;
        const t = office.tasks[id];
        if (t.status === 'DONE' && !showAllDone() && columns().done.findIndex((x) => x.id === id) >= DONE_PREVIEW) setShowAllDone(true);
        queueMicrotask(() => {
          const el = boardEl?.querySelector<HTMLElement>(`[data-task-id="${CSS.escape(id)}"]`);
          if (!el) return;
          el.scrollIntoView({ block: 'center', inline: 'center', behavior: reducedMotion() ? 'auto' : 'smooth' });
          el.focus({ preventScroll: true });
          setFlash(id);
          setTimeout(() => setFlash((f) => (f === id ? null : f)), 1800);
        });
      },
    ),
  );

  // ------------------------------------------------------------------ view
  const advisories = createMemo(() => boardAdvisories(alertsInOrder(office)));

  const subtitle = () => {
    const base = `${plural(total(), 'task')} · ${doneCount()} done`;
    if (filtering()) return `${base} · showing ${shownCount()} that match`;
    return `${base} · drag a card to reprioritize it or drop it on an idle agent`;
  };

  return (
    <div class="page" style={{ gap: '16px' }}>
      <div class="page__head">
        <div>
          <h1 class="page__title">Sprint board</h1>
          <p class="page__sub">{subtitle()}</p>
        </div>
        <div class="page__actions">
          <div role="group" aria-label="View" class="view-toggle">
            <a href={hashHref(ROUTES.board)} aria-current="page">
              Board
            </a>
            <a href={hashHref(ROUTES.workflow)}>Graph</a>
          </div>
          <Select
            aria-label="Filter by role"
            value={role()}
            onChange={(v) => setFilter('role', v)}
            options={[{ value: '', label: 'Role: All' }, ...roles().map(([value, label]) => ({ value, label: `Role: ${label}` }))]}
          />
          <Select
            aria-label="Filter by priority"
            value={pri()}
            onChange={(v) => setFilter('pri', v)}
            options={[
              { value: '', label: 'Priority: All' },
              { value: 'P1', label: 'Priority: P1' },
              { value: 'P2', label: 'Priority: P2' },
              { value: 'P3', label: 'Priority: P3' },
            ]}
          />
          <SearchInput label="Search tasks" placeholder="Search tasks" value={params.q ?? ''} onInput={(v) => setFilter('q', v)} style={{ width: '200px' }} />
          <Button variant="strong" onClick={() => overlays.openDialog('briefing')}>
            Status briefing
          </Button>
        </div>
      </div>

      <Show when={advisories().length}>
        <section aria-label="Scrum Master advisories" class="advisories">
          <For each={advisories()}>
            {(a) => (
              <article class="advisory" data-tone={advisoryTone(a)}>
                <span class="advisory__icon" aria-hidden="true">
                  <Icon name={ADVISORY_ICON[a.alert_type] ?? (advisoryTone(a) === 'info' ? 'info' : 'warning')} size={16} />
                </span>
                <div class="col grow" style={{ gap: '4px', 'min-width': 0 }}>
                  <h2>{a.title}</h2>
                  <p>{a.message}</p>
                  <Show
                    when={a.actions[0]}
                    fallback={
                      <button type="button" class="link" style={{ 'align-self': 'flex-start', 'font-size': '12.5px', 'font-weight': 600 }} onClick={() => overlays.openPanel('alerts', { alert: a.id })}>
                        Open in alerts
                      </button>
                    }
                  >
                    {(act) => (
                      <button
                        type="button"
                        class="link"
                        style={{ 'align-self': 'flex-start', 'font-size': '12.5px', 'font-weight': 600 }}
                        disabled={!!actions.busy(a.id)}
                        onClick={(e) => void actions.run({ alert: a, action: act(), anchor: e.currentTarget })}
                      >
                        {act().label}
                      </button>
                    )}
                  </Show>
                </div>
              </article>
            )}
          </For>
        </section>
      </Show>

      <Show when={filtering() && shownCount() === 0 && total() > 0}>
        <Notice
          tone="neutral"
          title="No tasks match these filters"
          action={
            <Button size="sm" onClick={() => setParams({ role: undefined, pri: undefined, q: undefined }, { replace: true })}>
              Clear filters
            </Button>
          }
        >
          Try another role, priority or search word.
        </Notice>
      </Show>

      <Show
        when={total() > 0}
        fallback={
          <EmptyState icon="board" title="No tasks yet">
            The Product Analyst writes the plan once the project starts. Tasks land here as soon as the brief is broken down.
          </EmptyState>
        }
      >
        <p id="board-dnd-help" class="visually-hidden">
          Press Space to pick up a card, the arrow keys to move it, Space to drop it and Escape to cancel. Press Enter to open it.
        </p>
        <p class="visually-hidden" aria-live="assertive" aria-atomic="true">
          {announce()}
        </p>
        <div class="board-scroll">
          <div class="board" ref={boardEl}>
            <For each={COLUMNS}>
              {(c) => {
                let list!: HTMLDivElement;
                const cards = () => {
                  const v = view()[c.key];
                  return c.key === 'done' && !showAllDone() ? v.slice(0, DONE_PREVIEW) : v;
                };
                const state = () => {
                  const d = drag();
                  if (!d) return undefined;
                  if (over()?.col === c.key) return 'over';
                  if (c.key === d.from) return undefined;
                  return targets().includes(c.key) ? 'legal' : 'closed';
                };
                const mouseSpot = () => {
                  const d = drag();
                  const o = over();
                  return d?.via === 'mouse' && o?.col === c.key ? o.index : -1;
                };
                const reason = () => {
                  const t = dragTask();
                  return t && state() === 'closed' ? closedReason(t, c.key, openBlockers(office, t)) : '';
                };
                return (
                  <section
                    class="board-col"
                    aria-labelledby={`col-${c.key}`}
                    data-drop={state()}
                    onDragOver={(e) => onColumnDragOver(c.key, list, e)}
                    onDragLeave={(e) => onColumnDragLeave(c.key, e)}
                    onDrop={(e) => {
                      e.preventDefault();
                      finish(over());
                    }}
                  >
                    <div class="board-col__head" ref={(el) => (heads[c.key] = el)}>
                      <i aria-hidden="true" style={{ background: c.dot }} />
                      <h2 id={`col-${c.key}`}>{c.label}</h2>
                      <span>{columns()[c.key].length}</span>
                    </div>
                    <Show when={reason()}>
                      <p class="board-col__closed">
                        <Icon name="lock" size={16} />
                        {reason()}
                      </p>
                    </Show>
                    <div class="board-col__list" ref={list} data-drop-end={mouseSpot() >= 0 && mouseSpot() === without(c.key).length ? 'true' : undefined}>
                      <For
                        each={cards()}
                        fallback={
                          <div class="board-col__empty">{state() === 'legal' || state() === 'over' ? 'Drop here' : filtering() ? 'No matches' : 'Nothing here'}</div>
                        }
                      >
                        {(t) => {
                          const model = createMemo(() => taskCardModel(office, t, maxRework()));
                          const before = () => {
                            const i = mouseSpot();
                            return i >= 0 && t.id !== drag()?.id && without(c.key)[i]?.id === t.id;
                          };
                          return (
                            <div class="board-slot" data-slot-id={t.id} data-drop-before={before() ? 'true' : undefined} data-highlight={flash() === t.id ? 'true' : undefined}>
                              <TaskCard
                                model={model()}
                                now={now()}
                                draggable={draggable(t)}
                                dragging={drag()?.via === 'mouse' && drag()?.id === t.id}
                                grabbed={drag()?.via === 'keyboard' && drag()?.id === t.id}
                                describedBy="board-dnd-help"
                                onOpen={() => open(t)}
                                onLink={(action) => onLink(t, action)}
                                onDragStart={(e) => onCardDragStart(t, e)}
                                onDragEnd={() => {
                                  if (drag()?.via === 'mouse') reset();
                                }}
                                onKeyDown={(e) => onCardKey(t, e)}
                              />
                            </div>
                          );
                        }}
                      </For>
                      <Show when={c.key === 'done' && view().done.length > DONE_PREVIEW}>
                        <button type="button" class="btn btn--ghost btn--sm" onClick={() => setShowAllDone((v) => !v)}>
                          {showAllDone() ? 'Show fewer' : `Show ${view().done.length - DONE_PREVIEW} more`}
                        </button>
                      </Show>
                    </div>
                  </section>
                );
              }}
            </For>
          </div>
        </div>
      </Show>

      <Show when={drag()?.via === 'mouse' && dragTask() && canAssignByDrop(dragTask()!)}>
        <div class="drop-agents" role="group" aria-label="Drop on an idle agent">
          <span class="drop-agents__label">
            <Icon name="hire" size={16} />
            {idleAgents().length ? 'Drop on an idle agent' : 'Nobody is idle. Drop on In progress to pick someone.'}
          </span>
          <For each={idleAgents()}>
            {(a) => (
              <div
                class="drop-agent"
                data-over={overAgent() === a.id ? 'true' : 'false'}
                onDragOver={(e) => {
                  e.preventDefault();
                  if (e.dataTransfer) e.dataTransfer.dropEffect = 'move';
                  setOver(null);
                  setOverAgent(a.id);
                }}
                onDragLeave={() => setOverAgent((id) => (id === a.id ? null : id))}
                onDrop={(e) => onAgentDrop(a, e)}
              >
                <AgentAvatar name={a.name} tint={a.avatar_tint} state="idle" size={28} />
                <span>{a.name}</span>
                <span class="drop-agent__role">{shortRole(a)}</span>
              </div>
            )}
          </For>
        </div>
      </Show>

      <Show when={picker()}>
        {(pk) => (
          <AgentPicker
            anchor={pk().anchor}
            label={`Who should take ${pk().task.key}?`}
            role={pk().task.assigned_role}
            onClose={() => setPicker(null)}
            onPick={(agent) => {
              const { task, spot } = pk();
              setPicker(null);
              void assign(task, agent, spot);
            }}
          />
        )}
      </Show>
      <actions.Host />
    </div>
  );
}
