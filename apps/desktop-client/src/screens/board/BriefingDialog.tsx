import { createMemo, createSignal, For, onMount, Show } from 'solid-js';
import { useOverlays } from '../../components/shell/nav';
import { AgentAvatar } from '../../components/product/Agent';
import { StatTile } from '../../components/product/Money';
import { Button } from '../../components/ui/Button';
import { CheckGlyph, Notice, Skeleton } from '../../components/ui/Feedback';
import { Dialog } from '../../components/ui/Overlay';
import { Icon } from '../../design/Icon';
import { copyText } from '../../lib/native';
import { clock, dayClock, duration, elapsed, money, moneyRange } from '../../lib/format';
import type { Alert, AlertAction, Briefing, Task } from '../../protocol';
import { now, office, query } from '../../stores/office';
import { agentName, agentSpend, scrumMaster } from '../../stores/selectors';
import { toast } from '../../stores/ui';
import { useAlertActions } from '../alerts/useAlertActions';
import { modelLabel } from '../office/SidePanel';
import './briefing.css';

/** The task a briefing line is about (lines start with the task key). */
export function taskOfLine(tasks: Record<string, Task>, line: string): Task | undefined {
  const key = /^(TSK-\d+)\b/.exec(line)?.[1];
  return key ? Object.values(tasks).find((t) => t.key === key) : undefined;
}

/** A briefing as plain text (Copy summary). */
export function briefingText(b: Briefing, projectName: string, nameOf: (id: string) => string): string {
  const lines = [`Status briefing · ${projectName} · ${clock(b.created_at)}`, '', b.summary, ''];
  lines.push(`Spent ${money(b.spent_usd)} of ${money(b.limit_usd)} · burn ${money(b.burn_per_hour_usd)}/h`);
  if (b.projection) lines.push(`Projected at finish ${moneyRange(b.projection.finish_low_usd, b.projection.finish_high_usd)}`);
  if (b.top_spender_agent_id) lines.push(`Highest spender: ${nameOf(b.top_spender_agent_id)}`);
  const section = (title: string, items: readonly string[]) => {
    if (!items.length) return;
    lines.push('', `${title}:`, ...items.map((i) => `- ${i}`));
  };
  section('Completed', b.completed);
  section('In progress', b.in_progress);
  section('Blocked', b.blockers);
  section(
    'Recommended next steps',
    b.recommendations.map((r, i) => `${i + 1}. ${r.text}`),
  );
  return lines.join('\n');
}

/** Status briefing (Standup artboard, plan P2.13). */
export default function BriefingDialog() {
  const overlays = useOverlays();
  const actions = useAlertActions();
  const [fresh, setFresh] = createSignal<Briefing | null>(null);
  const [loading, setLoading] = createSignal(false);
  const [error, setError] = createSignal<string | null>(null);
  const sam = () => scrumMaster(office);
  // The last briefing is cached in the office state (StandupReady); a fresh one replaces it.
  const briefing = createMemo(() => {
    const f = fresh();
    const cached = office.briefing && office.briefing.project_id === office.project?.id ? office.briefing : null;
    if (f && cached) return cached.created_at > f.created_at ? cached : f;
    return f ?? cached;
  });

  const load = async () => {
    setLoading(true);
    setError(null);
    try {
      const r = await query({ type: 'RequestStandup', project_id: office.project?.id ?? null }, 'Briefing', { timeoutMs: 30_000 });
      setFresh(r.briefing);
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Sam could not write the briefing.');
    } finally {
      setLoading(false);
    }
  };
  onMount(() => void load());

  const sub = () => {
    const b = briefing();
    const parts = [`${sam()?.name ?? 'Sam'}`, 'Scrum Master'];
    if (b) parts.push(dayClock(b.created_at, now()));
    const started = office.project?.started_at;
    if (b && started) parts.push(`${duration(b.created_at - started)} into the project`);
    return parts.join(' · ');
  };

  const copy = async () => {
    const b = briefing();
    if (!b) return;
    const ok = await copyText(briefingText(b, office.project?.name ?? 'Project', (id) => agentName(office, id)));
    toast(ok ? 'Summary copied.' : 'Could not copy the summary.');
  };

  /** The open alert behind a recommendation, so its action resolves the alert. */
  const alertFor = (text: string, action: AlertAction, i: number): Alert => {
    const match = Object.values(office.alerts).find((a) => a.title === text && a.actions.some((x) => x.kind === action.kind));
    return (
      match ?? {
        id: `briefing-${i}`,
        project_id: office.project?.id ?? '',
        severity: 'INFO',
        alert_type: 'BRIEFING',
        title: text,
        message: '',
        actions: [action],
        task_id: null,
        agent_id: null,
        approval_id: null,
        status: 'OPEN',
        dedupe_key: '',
        details: null,
        created_at: briefing()?.created_at ?? 0,
        resolved_at: null,
      }
    );
  };

  return (
    <>
      <Dialog
        size="briefing"
        title="Status briefing"
        onClose={overlays.closeDialog}
        head={
          <div class="dialog__head brief-head">
            <span class="brief-head__avatar">
              <AgentAvatar name={sam()?.name ?? 'Sam'} tint={sam()?.avatar_tint ?? '#26304D'} state={loading() ? 'working' : 'idle'} size={40} />
            </span>
            <div class="grow" style={{ 'min-width': 0 }}>
              <h2 class="dialog__title" aria-hidden="true">
                Status briefing
              </h2>
              <p class="dialog__sub">{sub()}</p>
            </div>
            <Show when={loading() && briefing()}>
              <span class="brief-updating" role="status">
                <span class="live-dot" />
                Updating…
              </span>
            </Show>
            <button type="button" class="btn btn--plain btn--icon" aria-label="Close briefing" onClick={overlays.closeDialog}>
              <Icon name="close" size={20} />
            </button>
          </div>
        }
        bodyClass="brief-body"
        footer={
          <>
            <span class="brief-foot">
              <Show when={briefing()} fallback="Sam reads the event log, the ledger and the blockers.">
                {(b) =>
                  b().model_id === 'rules' ? (
                    <>Written from the event log by Sam’s rules · no model call</>
                  ) : (
                    <>
                      Written from the event log by {modelLabel(b().model_id)} · <span class="num-mono">{money(b().cost_usd)}</span>
                    </>
                  )
                }
              </Show>
            </span>
            <Button disabled={!briefing()} onClick={() => void copy()}>
              Copy summary
            </Button>
            <Button variant="strong" onClick={overlays.closeDialog}>
              Done
            </Button>
          </>
        }
      >
        <Show when={error()}>
          <Notice
            tone="error"
            title="Sam could not write the briefing"
            action={
              <Button size="sm" busy={loading()} onClick={() => void load()}>
                Try again
              </Button>
            }
          >
            {error()}
            {briefing() ? ' The last briefing is shown below.' : ''}
          </Notice>
        </Show>
        <Show when={briefing()} fallback={<Show when={!error()}>{<BriefingSkeleton />}</Show>}>
          {(b) => <BriefingBody briefing={b()} onAction={(text, action, i, anchor) => void actions.run({ alert: alertFor(text, action, i), action, anchor })} busy={(text, action, i) => !!actions.busy(alertFor(text, action, i).id)} />}
        </Show>
      </Dialog>
      <actions.Host />
    </>
  );
}

function BriefingSkeleton() {
  return (
    <div class="col" style={{ gap: '18px' }} aria-busy="true" aria-label="Sam is writing the briefing">
      <Skeleton width="92%" height="18px" />
      <Skeleton width="64%" height="18px" />
      <div class="brief-stats">
        <Skeleton height="86px" />
        <Skeleton height="86px" />
        <Skeleton height="86px" />
      </div>
      <div class="brief-lists">
        <div class="col" style={{ gap: '8px' }}>
          <Skeleton width="40%" height="12px" />
          <Skeleton height="16px" />
          <Skeleton height="16px" />
        </div>
        <div class="col" style={{ gap: '8px' }}>
          <Skeleton width="40%" height="12px" />
          <Skeleton height="16px" />
          <Skeleton height="16px" />
        </div>
      </div>
    </div>
  );
}

function BriefingBody(props: {
  briefing: Briefing;
  onAction: (text: string, action: AlertAction, index: number, anchor: HTMLElement) => void;
  busy: (text: string, action: AlertAction, index: number) => boolean;
}) {
  const b = () => props.briefing;
  const pct = () => (b().limit_usd > 0 ? Math.min(1, b().spent_usd / b().limit_usd) : 0);
  const inside = () => (b().projection ? b().projection!.finish_high_usd <= b().limit_usd : true);
  const top = () => (b().top_spender_agent_id ? office.agents[b().top_spender_agent_id!] : undefined);

  return (
    <>
      <p class="brief-summary">{b().summary}</p>

      <div class="brief-stats">
        <StatTile
          label="Spent"
          figure={money(b().spent_usd)}
          unit={` of ${money(b().limit_usd)}`}
          meter={{ value: pct(), tone: pct() >= 1 ? 'frozen' : pct() >= (office.settings?.warn_fraction ?? 0.8) ? 'soft_cap' : 'running' }}
        />
        <StatTile
          label="Burn rate"
          figure={money(b().burn_per_hour_usd)}
          unit=" per hour"
          context={top() ? `Highest: ${top()!.name}, ${money(agentSpend(office, top()!.id))}` : 'Nobody has spent anything yet'}
        />
        <StatTile
          label="Projected at finish"
          figure={b().projection ? moneyRange(b().projection!.finish_low_usd, b().projection!.finish_high_usd) : '—'}
          context={b().projection ? `${inside() ? 'Inside' : 'Over'} the ${money(b().limit_usd)} cap` : 'Too early to tell'}
          contextTone={b().projection ? (inside() ? 'success' : 'error') : 'default'}
        />
      </div>

      <div class="brief-lists">
        <section aria-labelledby="brief-done" class="brief-list">
          <h3 id="brief-done" class="overline">
            Completed
          </h3>
          <ul>
            <For each={b().completed} fallback={<li class="brief-empty">Nothing finished yet.</li>}>
              {(line) => {
                const t = () => taskOfLine(office.tasks, line);
                return (
                  <li>
                    <span class="brief-glyph" data-tone="done" aria-hidden="true">
                      <CheckGlyph size={14} color="var(--idle)" />
                    </span>
                    <span>
                      {t()?.title ?? line}{' '}
                      <Show when={t()?.completed_at}>
                        <span class="num-mono brief-time">{clock(t()!.completed_at)}</span>
                      </Show>
                    </span>
                  </li>
                );
              }}
            </For>
          </ul>
        </section>
        <section aria-labelledby="brief-now" class="brief-list">
          <h3 id="brief-now" class="overline">
            In progress
          </h3>
          <ul>
            <For each={b().in_progress}>
              {(line) => {
                const t = () => taskOfLine(office.tasks, line);
                const owner = () => (t()?.assigned_agent_id ? office.agents[t()!.assigned_agent_id!] : undefined);
                return (
                  <li>
                    <span class="brief-glyph" data-tone="working" aria-hidden="true">
                      <i />
                    </span>
                    <Show when={t()} fallback={<span>{line}</span>}>
                      {(task) => (
                        <span>
                          <Show when={owner()}>
                            <strong>{owner()!.name}</strong> ·{' '}
                          </Show>
                          {task().title}
                          <Show when={task().started_at}> · <span class="num-mono">{elapsed(now() - task().started_at!)}</span></Show> ·{' '}
                          <span class="num-mono">{money(task().spent_usd)}</span>
                        </span>
                      )}
                    </Show>
                  </li>
                );
              }}
            </For>
            <For each={b().blockers}>
              {(line) => (
                <li>
                  <span class="brief-glyph" data-tone="error" aria-hidden="true">
                    <Icon name="warning" size={16} />
                  </span>
                  <span>
                    <strong>Blocked</strong> · {line}
                  </span>
                </li>
              )}
            </For>
            <Show when={!b().in_progress.length && !b().blockers.length}>
              <li class="brief-empty">Nobody is working right now.</li>
            </Show>
          </ul>
        </section>
      </div>

      <Show when={b().recommendations.length}>
        <section aria-labelledby="brief-rec" class="col" style={{ gap: '8px' }}>
          <h3 id="brief-rec" class="overline">
            Recommended next steps
          </h3>
          <ol class="brief-recs">
            <For each={b().recommendations}>
              {(r, i) => (
                <li>
                  <span class="brief-recs__n" data-first={i() === 0 ? 'true' : 'false'}>
                    {i() + 1}
                  </span>
                  <span class="grow">{r.text}</span>
                  <Show when={r.action}>
                    {(act) => (
                      <Button
                        size="sm"
                        variant={i() === 0 ? 'decision' : 'secondary'}
                        busy={props.busy(r.text, act(), i())}
                        onClick={(e) => props.onAction(r.text, act(), i(), e.currentTarget)}
                      >
                        {act().label}
                      </Button>
                    )}
                  </Show>
                </li>
              )}
            </For>
          </ol>
        </section>
      </Show>
    </>
  );
}
