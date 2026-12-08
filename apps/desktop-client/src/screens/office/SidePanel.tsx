import { A } from '@solidjs/router';
import { createMemo, createSignal, For, Match, Show, Switch } from 'solid-js';
import { useOverlays } from '../../components/shell/nav';
import { AgentAvatar, AgentRow, StatusDotPill } from '../../components/product/Agent';
import { MiniLiveStream } from '../../components/product/LiveStream';
import { Button } from '../../components/ui/Button';
import { FilterChips } from '../../components/ui/Selection';
import { Icon } from '../../design/Icon';
import { clock, elapsed, money } from '../../lib/format';
import type { Agent, DefectReport, Task } from '../../protocol';
import { conn, now, office, request } from '../../stores/office';
import {
  agentActivity,
  agentName,
  agentNeedsYou,
  agentSpend,
  agentsInOrder,
  compareTasks,
  idleSince,
  isScrumMaster,
  openBlockers,
  scrumMaster,
  shortRole,
  stateLabel,
  visibleState,
} from '../../stores/selectors';
import { toast, toastError } from '../../stores/ui';
import { selectAgent, selectedAgent, setSideTab, setTeamFilter, sideTab, teamFilter, type SideTab } from '../../stores/view';
import { modelLabel } from '../../lib/format';

export { modelLabel };

type Kind = 'work' | 'error' | 'wait' | 'idle' | 'paused' | 'lead';

function kindOf(a: Agent): Kind {
  if (isScrumMaster(a) && a.state !== 'FROZEN') return 'lead';
  switch (visibleState(a)) {
    case 'working':
      return 'work';
    case 'error':
      return 'error';
    case 'waiting':
      return 'wait';
    case 'paused':
      return 'paused';
    default:
      return 'idle';
  }
}

/** The newest defect report about this agent's task (handoff packet, else the failure-loop alert). */
export function latestDefect(a: Agent): { report: DefectReport; from: string | null } | null {
  const taskId = a.current_task_id;
  for (const h of office.handoffs) {
    if (h.packet.defect_report && (h.to_agent_id === a.id || (taskId && h.task_id === taskId))) {
      return { report: h.packet.defect_report, from: h.from_agent_id };
    }
  }
  for (const al of Object.values(office.alerts)) {
    const d = al.details as Record<string, unknown> | null;
    if ((al.agent_id === a.id || (taskId && al.task_id === taskId)) && d && typeof d === 'object' && d.defect) {
      return { report: d.defect as DefectReport, from: typeof d.from === 'string' ? d.from : null };
    }
  }
  return null;
}

/** What Sam would hand this idle agent next: the top Ready card for their role. */
export function suggestedTask(a: Agent): Task | undefined {
  const ready = Object.values(office.tasks).filter((t) => t.kind === 'WORK' && t.status === 'READY');
  const mine = ready.filter((t) => t.assigned_role === a.role).sort(compareTasks);
  return mine[0];
}

/** The office side panel (Main artboard): Inspector, Team and Activity. */
export function SidePanel() {
  const team = createMemo(() => agentsInOrder(office));
  const needs = createMemo(() => team().filter(agentNeedsYou).length);
  const tabs: { key: SideTab; label: string }[] = [
    { key: 'inspector', label: 'Inspector' },
    { key: 'team', label: 'Team' },
    { key: 'activity', label: 'Activity' },
  ];
  const onKey = (e: KeyboardEvent) => {
    const i = tabs.findIndex((t) => t.key === sideTab());
    let n = i;
    if (e.key === 'ArrowRight') n = (i + 1) % tabs.length;
    else if (e.key === 'ArrowLeft') n = (i + tabs.length - 1) % tabs.length;
    else return;
    e.preventDefault();
    setSideTab(tabs[n].key);
    (e.currentTarget as HTMLElement).querySelectorAll<HTMLButtonElement>('[role=tab]')[n]?.focus();
  };
  return (
    <aside class="side" aria-label="Details">
      <div class="side__tabs" role="tablist" aria-label="Side panel" onKeyDown={onKey}>
        <For each={tabs}>
          {(t) => (
            <button
              type="button"
              role="tab"
              id={`side-tab-${t.key}`}
              aria-controls={`side-panel-${t.key}`}
              aria-selected={sideTab() === t.key ? 'true' : 'false'}
              tabindex={sideTab() === t.key ? 0 : -1}
              onClick={() => setSideTab(t.key)}
            >
              {t.label}
              <Show when={t.key === 'team' && needs() > 0}>
                <span class="side__count" aria-label={`${needs()} need you`}>
                  {needs()}
                </span>
              </Show>
            </button>
          )}
        </For>
      </div>
      <Switch>
        <Match when={sideTab() === 'inspector'}>
          <div role="tabpanel" id="side-panel-inspector" aria-labelledby="side-tab-inspector" class="side__panel">
            <InspectorPanel />
          </div>
        </Match>
        <Match when={sideTab() === 'team'}>
          <div role="tabpanel" id="side-panel-team" aria-labelledby="side-tab-team" class="side__panel" style={{ gap: '16px' }}>
            <TeamPanel />
          </div>
        </Match>
        <Match when={sideTab() === 'activity'}>
          <div role="tabpanel" id="side-panel-activity" aria-labelledby="side-tab-activity" class="side__panel" style={{ gap: '20px' }}>
            <ActivityPanel />
          </div>
        </Match>
      </Switch>
    </aside>
  );
}

/** The agent shown in the inspector: the selection, else whoever needs you, else the first person at work. */
export function inspectedAgent(): Agent | undefined {
  const id = selectedAgent();
  const a = id ? office.agents[id] : undefined;
  if (a && !a.dismissed_at) return a;
  const list = agentsInOrder(office);
  return list.find((x) => visibleState(x) === 'error') ?? list.find((x) => visibleState(x) === 'working' && !isScrumMaster(x)) ?? list[0];
}

function InspectorPanel() {
  const overlays = useOverlays();
  const agent = () => inspectedAgent();
  return (
    <Show
      when={agent()}
      fallback={
        <div class="col" style={{ gap: '12px' }}>
          <p class="ins-text">Nobody is on the floor yet. Hire your first agent to get started.</p>
          <Button variant="primary" icon="hire" onClick={() => overlays.openDialog('hire', { step: '1' })}>
            Hire agent
          </Button>
        </div>
      }
    >
      {(a) => <AgentInspector agent={a()} />}
    </Show>
  );
}

function AgentInspector(props: { agent: Agent }) {
  const overlays = useOverlays();
  const a = () => props.agent;
  const vs = () => visibleState(a());
  const kind = () => kindOf(a());
  const task = () => (a().current_task_id ? office.tasks[a().current_task_id!] : undefined);
  const [busy, setBusy] = createSignal<string | null>(null);

  const run = async (key: string, fn: () => Promise<unknown>, done?: string) => {
    setBusy(key);
    try {
      await fn();
      if (done) toast(done);
    } catch (e) {
      toastError(e);
    } finally {
      setBusy(null);
    }
  };

  const progress = () => {
    const p = task()?.progress;
    if (!p || !p.steps.length) return null;
    const pct = Math.round(((Math.min(p.current, p.steps.length - 1) + 1) / p.steps.length) * 100);
    const label = p.label ?? p.steps[p.current] ?? '';
    return { pct, text: `Step ${Math.min(p.current + 1, p.steps.length)} of ${p.steps.length}${label ? ` · ${label}` : ''}` };
  };
  const taskMeta = () => {
    const t = task();
    if (!t) return '';
    const since = t.started_at ?? t.updated_at;
    switch (kind()) {
      case 'error':
        return t.rework_count > 0 ? `Failed QA ${t.rework_count}× · ${money(t.spent_usd)}` : `Blocked · ${money(t.spent_usd)}`;
      case 'wait': {
        if (a().state === 'PAUSED_HITL') return 'Paused · waiting for you';
        const b = openBlockers(office, t)[0];
        return b ? `Blocked by ${b.key}` : `Waiting · ${money(t.spent_usd)}`;
      }
      default:
        return `${elapsed(now() - since)} · ${money(t.spent_usd)}`;
    }
  };
  const defect = createMemo(() => (kind() === 'error' ? latestDefect(a()) : null));
  const suggestion = createMemo(() => (kind() === 'idle' ? suggestedTask(a()) : undefined));
  const isQa = () => /QA|TEST/i.test(a().role);
  const heldEdits = () => office.leases.filter((l) => l.agent_id === a().id && l.kind === 'WRITE').length;

  return (
    <>
      <div class="ins-head">
        <AgentAvatar name={a().name} tint={a().avatar_tint} state={vs()} size={52} halo />
        <div class="col grow" style={{ gap: '3px', 'min-width': 0 }}>
          <div class="row" style={{ 'flex-wrap': 'wrap', gap: '4px 10px' }}>
            <h2 class="ins-head__name">{a().name}</h2>
            <StatusDotPill state={vs()} label={stateLabel(vs())} />
          </div>
          <p class="ins-head__role">
            {shortRole(a())} · {modelLabel(a().primary_model)}
          </p>
        </div>
      </div>

      <Show when={task() && kind() !== 'lead'}>
        <div class="ins-block">
          <div class="ins-block__row">
            <span class="overline">Current task</span>
            <a class="num-mono" href={`#/board?task=${task()!.id}`} style={{ 'font-size': '12px', color: 'var(--ink-muted)', 'text-decoration': 'none' }}>
              {task()!.key}
            </a>
          </div>
          <span class="ins-task-title">{task()!.title}</span>
          <Show
            when={kind() === 'work' && progress()}
            fallback={
              <span class="num-mono" style={{ 'font-size': '12px', 'line-height': '18px', color: kind() === 'error' ? 'var(--error-ink)' : 'var(--ink-muted)' }}>
                {taskMeta()}
              </span>
            }
          >
            {(p) => (
              <>
                <span class="ins-progress" role="progressbar" aria-label="Task progress" aria-valuemin="0" aria-valuemax="100" aria-valuenow={p().pct}>
                  <span style={{ width: `${p().pct}%` }} />
                </span>
                <span class="ins-meta">
                  <span>{p().text}</span>
                  <span class="num-mono" style={{ 'font-size': '12px', color: 'var(--ink-muted)', 'white-space': 'nowrap' }}>
                    {taskMeta()}
                  </span>
                </span>
              </>
            )}
          </Show>
        </div>
      </Show>

      <Switch>
        <Match when={kind() === 'work'}>
          <MiniLiveStream agentId={a().id} codeLabel={isQa() ? 'Tests' : 'Code'} fallbackThought={task()?.progress?.thought ?? a().status_bubble} />
          <div class="ins-actions">
            <Button variant="decision" icon="tap" onClick={() => overlays.tap(a().id)}>
              Tap {a().name} on the shoulder
            </Button>
            <Button variant="secondary" onClick={() => overlays.inspect(a().id)}>
              Open the full inspector
            </Button>
          </div>
        </Match>

        <Match when={kind() === 'error'}>
          <Show
            when={defect()}
            fallback={<p class="ins-text">{a().name} is stuck{task() ? ` on ${task()!.key}` : ''}. Open the alert to see why, or tap in with a hint.</p>}
          >
            {(df) => (
              <div class="ins-defect">
                <span class="ins-defect__label">Defect report from {agentName(office, df().from, 'QA')}</span>
                <span style={{ 'font-size': '14px', 'line-height': '21px' }}>{df().report.blocking_issues[0]?.issue ?? 'Blocking issues found.'}</span>
                <Show when={df().report.blocking_issues[0]}>
                  {(i) => (
                    <span class="num-mono" style={{ 'font-size': '12px', 'line-height': '18px', color: 'var(--ink-muted)' }}>
                      {i().file}
                      {i().line_range ? ` · lines ${i().line_range!.replace('-', '–')}` : ''}
                    </span>
                  )}
                </Show>
                <Show when={df().report.blocking_issues[0]?.expected_fix}>
                  <span style={{ 'font-size': '13px', 'line-height': '19px', color: 'var(--ink-secondary)' }}>
                    <strong style={{ 'font-weight': 600, color: 'var(--ink)' }}>Expected fix:</strong> {df().report.blocking_issues[0].expected_fix}
                  </span>
                </Show>
                <button type="button" class="link" style={{ 'align-self': 'flex-start', color: 'var(--error-ink)', 'font-weight': 600 }} onClick={() => overlays.openPanel('alerts')}>
                  Open the full report
                </button>
              </div>
            )}
          </Show>
          <div class="ins-actions">
            <Button variant="decision" icon="tap" onClick={() => overlays.tap(a().id)}>
              Tap {a().name} on the shoulder
            </Button>
            <Button variant="secondary" onClick={() => overlays.openDialog('hire', { step: '1', role: a().role })}>
              Hire a senior debugger
            </Button>
          </div>
        </Match>

        <Match when={kind() === 'wait'}>
          <Switch>
            <Match when={a().state === 'PAUSED_HITL'}>
              <p class="ins-text">
                {a().name} stopped at a safe step boundary.{' '}
                {heldEdits() ? `${heldEdits()} uncommitted edit${heldEdits() === 1 ? ' is' : 's are'} on hold` : 'Work is on hold'} until you give a directive.
              </p>
              <Button variant="decision" style={{ height: '42px', 'border-radius': '10px' }} onClick={() => overlays.tap(a().id)}>
                Write the directive
              </Button>
            </Match>
            <Match when={a().state === 'WAITING_SLOT'}>
              <p class="ins-text">{a().name} is ready to go and waits for a free model slot. Waiting costs nothing.</p>
              <A href="/settings#concurrency" class="btn btn--secondary" style={{ height: '42px', 'border-radius': '10px', 'justify-content': 'center' }}>
                Allow more agents at once
              </A>
            </Match>
            <Match when={true}>
              <p class="ins-text">
                {(() => {
                  const t = task();
                  const b = t ? openBlockers(office, t)[0] : undefined;
                  const holder = b?.assigned_agent_id ? agentName(office, b.assigned_agent_id) : null;
                  return b
                    ? `${a().name} starts the moment ${holder ? `${holder}’s ` : ''}${b.key} is done. Waiting costs nothing.`
                    : `${a().name} is waiting on a colleague. Waiting costs nothing.`;
                })()}
              </p>
              <A href={task() ? `/board?task=${task()!.id}` : '/board'} class="btn btn--secondary" style={{ height: '42px', 'border-radius': '10px', 'justify-content': 'center' }}>
                See what {a().name} is waiting on
              </A>
            </Match>
          </Switch>
        </Match>

        <Match when={kind() === 'idle'}>
          <p class="ins-text">
            {(() => {
              const mins = Math.floor(Math.max(0, now() - idleSince(office, a())) / 60000);
              return mins >= 1 ? `${a().name} has been free for ${mins} minute${mins === 1 ? '' : 's'}.` : `${a().name} is free and ready for the next card.`;
            })()}
          </p>
          <div class="ins-block">
            <span class="overline">{scrumMaster(office)?.name ?? 'Sam'} suggests</span>
            <Show
              when={suggestion()}
              fallback={<span class="ins-suggest" style={{ color: 'var(--ink-muted)', 'font-size': '13px' }}>Nothing in Ready matches {a().name}’s role right now.</span>}
            >
              {(t) => (
                <span class="ins-suggest">
                  <span class="num-mono" style={{ 'font-size': '12px', 'line-height': '18px', color: 'var(--ink-muted)' }}>
                    {t().key}
                  </span>
                  <span style={{ 'font-size': '14px', 'line-height': '20px', 'font-weight': 600 }}>{t().title}</span>
                </span>
              )}
            </Show>
          </div>
          <div class="ins-actions">
            <Show when={suggestion()}>
              {(t) => (
                <Button
                  variant="primary"
                  busy={busy() === 'assign'}
                  onClick={() => run('assign', () => request({ type: 'AssignTaskManually', task_id: t().id, agent_id: a().id }), `${t().key} is on ${a().name}’s desk.`)}
                >
                  Assign to {a().name}
                </Button>
              )}
            </Show>
            <A href="/board" class="btn btn--secondary">
              Pick from the backlog
            </A>
          </div>
        </Match>

        <Match when={kind() === 'paused'}>
          <Switch>
            <Match when={a().frozen_reason === 'BUDGET_CAP'}>
              <p class="ins-text">
                Stopped at the {money(office.budget?.limit_usd ?? office.project?.budget_limit_usd ?? 0)} budget cap. Nothing is lost; work resumes the moment you raise the cap.
              </p>
              <Button variant="decision" icon="budget" style={{ height: '42px', 'border-radius': '10px' }} onClick={() => overlays.openDialog('cap')}>
                Raise the cap
              </Button>
            </Match>
            <Match when={a().frozen_reason === 'BENCHED'}>
              <p class="ins-text">Benched by you. {a().name} keeps the desk and costs nothing.</p>
              <Button
                variant="primary"
                icon="play"
                busy={busy() === 'resume'}
                style={{ height: '42px', 'border-radius': '10px' }}
                onClick={() => run('resume', () => request({ type: 'FireOrFreezeAgent', agent_id: a().id, action: 'RESUME' }), `${a().name} is back at work.`)}
              >
                Bring {a().name} back
              </Button>
            </Match>
            <Match when={a().frozen_reason === 'DISK_LOW'}>
              <p class="ins-text">Paused because the disk is almost full. Free some space, then resume.</p>
              <A href="/settings#recovery" class="btn btn--secondary" style={{ height: '42px', 'border-radius': '10px', 'justify-content': 'center' }}>
                Open storage settings
              </A>
            </Match>
            <Match when={true}>
              <p class="ins-text">Paused with everyone else. Work in flight is saved.</p>
              <Button
                variant="primary"
                icon="play"
                busy={busy() === 'resume-all'}
                style={{ height: '42px', 'border-radius': '10px' }}
                onClick={() => run('resume-all', () => request({ type: 'ResumeAll', project_id: office.project?.id ?? null }), 'The office is running again.')}
              >
                Resume everyone
              </Button>
            </Match>
          </Switch>
        </Match>

        <Match when={kind() === 'lead'}>
          <p class="ins-text">
            {a().name} watches every desk and every card, and tells you about loops, bottlenecks and idle time before they cost you.
          </p>
          <div class="ins-stats">
            <span>
              <strong class="num-mono" style={{ 'font-family': 'var(--font-display)' }}>
                {Object.values(office.tasks).filter((t) => t.kind === 'WORK' && t.status !== 'DONE').length}
              </strong>
              <em>tasks watched</em>
            </span>
            <span>
              <strong>{Object.keys(office.alerts).length}</strong>
              <em>open alerts</em>
            </span>
            <span>
              <strong>{money(agentSpend(office, a().id))}</strong>
              <em>spent watching</em>
            </span>
          </div>
          <Button variant="strong" style={{ height: '42px', 'border-radius': '10px' }} onClick={() => overlays.openDialog('briefing')}>
            Ask {a().name} for a briefing
          </Button>
        </Match>
      </Switch>
    </>
  );
}

function TeamPanel() {
  const team = createMemo(() => agentsInOrder(office));
  const shown = createMemo(() => {
    const f = teamFilter();
    return team().filter((a) => (f === 'all' ? true : f === 'idle' ? visibleState(a) === 'idle' : agentNeedsYou(a)));
  });
  const selected = () => inspectedAgent()?.id;
  return (
    <>
      <div class="row row--between" style={{ gap: '8px' }}>
        <FilterChips
          label="Filter team"
          size="sm"
          value={teamFilter()}
          onChange={setTeamFilter}
          options={[
            { value: 'all', label: 'All', count: team().length },
            { value: 'idle', label: 'Idle', count: team().filter((a) => visibleState(a) === 'idle').length },
            { value: 'needs', label: 'Needs you', count: team().filter(agentNeedsYou).length },
          ]}
        />
        <A href="/team" style={{ 'font-size': '13px', 'font-weight': 600, color: 'var(--action-ink)', 'text-decoration': 'none' }}>
          Manage
        </A>
      </div>
      <div class="col" style={{ gap: '4px' }}>
        <For each={shown()} fallback={<p style={{ margin: 0, padding: '12px 10px', 'font-size': '13px', color: 'var(--ink-muted)' }}>No one matches this filter right now.</p>}>
          {(a) => (
            <AgentRow
              agent={a}
              role={shortRole(a)}
              activity={agentActivity(office, a, now())}
              selected={selected() === a.id}
              compact
              onClick={() => selectAgent(a.id)}
            />
          )}
        </For>
      </div>
    </>
  );
}

function actorName(actor: string): string {
  if (actor === 'user' || actor === 'ceo') return 'You';
  if (actor === 'budget') return 'Budget';
  if (actor === 'system') return 'Office';
  return agentName(office, actor);
}

function ActivityPanel() {
  const overlays = useOverlays();
  const live = () => conn().status === 'open';
  return (
    <>
      <span class="activity-live" data-off={live() ? 'false' : 'true'}>
        <i aria-hidden="true" />
        {live() ? 'Live · updates as it happens' : 'Offline · showing the last known state'}
      </span>
      <ol class="activity" aria-live="polite" aria-relevant="additions">
        <For each={office.activity.slice(0, 14)} fallback={<li style={{ display: 'block', color: 'var(--ink-muted)', 'font-size': '13px' }}>Nothing has happened yet.</li>}>
          {(e) => (
            <li>
              <time datetime={new Date(e.ts).toISOString()}>{clock(e.ts)}</time>
              <p>
                <strong>{actorName(e.actor)}</strong> {e.text}
              </p>
            </li>
          )}
        </For>
      </ol>
      <Button variant="secondary" style={{ height: '42px', 'border-radius': '10px' }} onClick={() => overlays.openPanel('alerts')}>
        <Icon name="alerts" size={16} />
        Open alerts and approvals
      </Button>
    </>
  );
}
