// Costs and budget (plan P2.17, Budget artboard): spend, burn rate, Sam's projection and the
// soft-warning ETA; the cumulative spend chart against the cap; spend by employee, model and task;
// the circuit breakers with "Edit limits"; the live ledger and "Export ledger CSV".

import { createEffect, createMemo, createSignal, For, on, Show } from 'solid-js';
import { StatTile } from '../../components/product/Money';
import { hashHref, ROUTES, useOverlays } from '../../components/shell/nav';
import { WaitForOffice } from '../../components/shell/Wait';
import { Button, LinkButton } from '../../components/ui/Button';
import { Meter, Notice, Skeleton } from '../../components/ui/Feedback';
import { clock, clockSeconds, listJoin, money, percent, plural } from '../../lib/format';
import { saveTextFile } from '../../lib/native';
import type { LedgerEntry } from '../../protocol';
import { latestBlueprint } from '../../stores/catalog';
import { conn, now, office, query } from '../../stores/office';
import { agentsInOrder, budgetGauge, isScrumMaster } from '../../stores/selectors';
import { toast, toastError } from '../../stores/ui';
import {
  agentRows,
  gateSpans,
  ledgerCsv,
  ledgerModel,
  ledgerTokens,
  mergeLedger,
  modelRows,
  projectionLine,
  softWarningLine,
  spendSeries,
  streamingCount,
  taskRows,
} from './model';
import { SpendChart } from './SpendChart';
import './costs.css';

const PAGE = 500;
const MAX_ROWS = 20_000;

/** Every ledger row of a project, newest first (paged `GetLedgerPage`). */
export async function loadLedger(projectId: string, max = MAX_ROWS): Promise<LedgerEntry[]> {
  const out: LedgerEntry[] = [];
  let before: number | null = null;
  for (;;) {
    const r: { entries: LedgerEntry[]; next_before_id: number | null } = await query(
      { type: 'GetLedgerPage', project_id: projectId, before_id: before, limit: PAGE },
      'LedgerPage',
    );
    out.push(...r.entries);
    if (r.next_before_id === null || !r.entries.length || out.length >= max) break;
    before = r.next_before_id;
  }
  return out;
}

export default function Costs() {
  return (
    <WaitForOffice needProject>
      <CostsPage />
    </WaitForOffice>
  );
}

function CostsPage() {
  const overlays = useOverlays();
  const [history, setHistory] = createSignal<LedgerEntry[]>([]);
  const [loadState, setLoadState] = createSignal<'loading' | 'ready' | 'error'>('loading');
  const [loadError, setLoadError] = createSignal<string | null>(null);
  const [exporting, setExporting] = createSignal(false);
  const [hoverAgent, setHoverAgent] = createSignal<string | null>(null);
  const [shown, setShown] = createSignal(8);
  const [caps, setCaps] = createSignal<{ name: string; cap: number }[] | null>(null);

  let seq = 0;
  const reload = (projectId: string) => {
    const run = ++seq;
    setLoadState('loading');
    loadLedger(projectId)
      .then((rows) => {
        if (run !== seq) return;
        setHistory(rows);
        setLoadState('ready');
      })
      .catch((e) => {
        if (run !== seq) return;
        setLoadError(e instanceof Error ? e.message : String(e));
        setLoadState('error');
      });
  };
  createEffect(on(() => office.project?.id, (id) => id && reload(id)));

  // Per-task caps live on each blueprint's model settings.
  const capKey = createMemo(() => agentsInOrder(office).map((a) => `${a.id}@${a.current_rev}`).join('|'));
  createEffect(
    on(capKey, () => {
      const people = agentsInOrder(office).filter((a) => !isScrumMaster(a));
      Promise.all(people.map(async (a) => ({ name: a.name, cap: (await latestBlueprint(a.id)).blueprint.llm_config.task_spend_cap_usd })))
        .then((rows) => setCaps(rows.filter((r): r is { name: string; cap: number } => r.cap !== null && r.cap > 0)))
        .catch(() => setCaps([]));
    }),
  );

  const ledger = createMemo(() => mergeLedger(history(), office.ledger));
  const gauge = createMemo(() => budgetGauge(office));
  const b = () => office.budget;
  const limit = () => gauge().limit;
  const spent = () => gauge().spent;
  const warnFraction = () => b()?.warn_fraction ?? office.settings?.warn_fraction ?? 0.8;
  const warnAt = () => limit() * warnFraction();

  // The chart runs from the project's start to now, refreshed every half minute.
  const endAt = createMemo(() => office.project?.completed_at ?? Math.ceil(now() / 30_000) * 30_000);
  const startAt = createMemo(() => {
    const first = ledger()[ledger().length - 1]?.timestamp;
    const p = office.project;
    return Math.min(p?.started_at ?? first ?? p?.created_at ?? endAt(), first ?? Infinity);
  });
  const points = createMemo(() => spendSeries(ledger(), startAt(), endAt()));
  const gates = createMemo(() => gateSpans(Object.values(office.tasks), Object.values(office.approvals), endAt()));
  const chartLabel = createMemo(() => {
    const pts = points();
    const last = pts[pts.length - 1];
    const held = gates().length ? `, flat while ${listJoin(gates().map((g) => g.title.toLowerCase()))} waited` : '';
    return `Cumulative spend rises from $0 at ${clock(startAt())} to ${money(last?.v ?? 0)} at ${clock(last?.t ?? endAt())}${held}. The cap is ${money(limit())} and the warning is at ${money(warnAt())}.`;
  });

  const people = createMemo(() => agentsInOrder(office));
  const byAgent = createMemo(() => agentRows(b() ?? null, people()));
  const totalSpent = createMemo(() => byAgent().reduce((n, r) => n + r.cost, 0));
  const agentNote = createMemo(() => {
    const id = hoverAgent();
    const row = id ? byAgent().find((r) => r.id === id) : null;
    if (row) return totalSpent() > 0 ? `${row.name} is ${percent(row.cost / totalSpent())} of spend so far.` : `${row.name} has not spent anything yet.`;
    const idle = byAgent().filter((r) => r.cost === 0).map((r) => r.name);
    const tail = idle.length ? ` ${listJoin(idle)} ${idle.length === 1 ? 'has' : 'have'} not started work.` : '';
    return `Hover a row for its share.${tail}`;
  });
  const byModel = createMemo(() => modelRows(b() ?? null, ledger(), office.agents));
  const byTask = createMemo(() => taskRows(office));
  const projection = createMemo(() => projectionLine(b()?.projection ?? null, limit()));
  const soft = createMemo(() => softWarningLine(b() ?? null));
  const streaming = createMemo(() => streamingCount(people()));

  async function exportCsv() {
    const p = office.project;
    if (!p) return;
    setExporting(true);
    try {
      const rows = await loadLedger(p.id, Number.MAX_SAFE_INTEGER);
      const saved = await saveTextFile(`${p.slug || 'project'}-ledger.csv`, ledgerCsv(rows, office), 'text/csv');
      if (saved) toast(`Saved the ledger: ${plural(rows.length, 'row')}.`);
    } catch (e) {
      toastError(e, 'Could not export the ledger');
    } finally {
      setExporting(false);
    }
  }

  return (
    <div class="page" style={{ gap: '16px' }}>
      <div class="page__head">
        <div>
          <h1 class="page__title">Costs and budget</h1>
          <p class="page__sub">Every model call is metered from the local pricing table. Figures update as tokens stream.</p>
        </div>
        <div class="page__actions">
          <Button icon="download" busy={exporting()} onClick={() => void exportCsv()}>
            Export ledger CSV
          </Button>
          <Button variant="strong" onClick={() => overlays.openDialog('cap')}>
            Raise the cap
          </Button>
        </div>
      </div>

      <div class="costs-tiles">
        <StatTile label="Spent" figure={money(spent())} unit={`of ${money(limit())}`}>
          <Meter value={gauge().pct} tone={gauge().meter} label={`${percent(gauge().pct)} of the cap used`} />
        </StatTile>
        <StatTile
          label="Burn rate"
          figure={money(b()?.burn_per_hour_usd ?? 0)}
          unit="per hour"
          context={`Last 10 minutes, ${streaming() ? `${plural(streaming(), 'agent')} streaming` : 'nobody streaming'}`}
        />
        <StatTile label="Projected at finish" figure={projection().figure} context={projection().context} contextTone={projection().tone} />
        <StatTile label="Soft warning" figure={soft().figure} unit={soft().unit || undefined} context={soft().context} />
      </div>

      <div class="costs-layout">
        <div class="costs-main">
          <section class="costs-card" aria-labelledby="spend-h">
            <div class="costs-card__head">
              <h2 id="spend-h" class="costs-h2">
                Spend so far, against the cap
              </h2>
              <span class="costs-muted">
                {clock(startAt())} → {office.project?.completed_at ? clock(office.project.completed_at) : 'now'}
                {gates().length ? ` · flat while ${gates().length === 1 ? 'the gate' : 'the gates'} waited` : ''}
              </span>
            </div>
            <Show when={loadState() !== 'error'} fallback={<Notice tone="error" title="The ledger did not load" action={<LinkButton onClick={() => reload(office.project!.id)}>Try again</LinkButton>}>{loadError()}</Notice>}>
              <Show when={loadState() === 'ready'} fallback={<Skeleton height="240px" />}>
                <SpendChart points={points()} limit={limit()} warnAt={warnAt()} gates={gates()} label={chartLabel()} />
              </Show>
            </Show>
          </section>

          <div class="costs-pair">
            <section class="costs-card" aria-labelledby="agent-h">
              <h2 id="agent-h" class="costs-h2">
                By employee
              </h2>
              <ol class="costs-bars costs-bars--agents">
                <For each={byAgent()}>
                  {(r) => (
                    <li
                      tabIndex={0}
                      data-on={hoverAgent() === r.id ? 'true' : undefined}
                      aria-label={`${r.name}, ${r.role}: ${money(r.cost)}${totalSpent() > 0 ? `, ${percent(r.cost / totalSpent())} of spend` : ''}`}
                      onMouseEnter={() => setHoverAgent(r.id)}
                      onMouseLeave={() => setHoverAgent(null)}
                      onFocus={() => setHoverAgent(r.id)}
                      onBlur={() => setHoverAgent(null)}
                    >
                      <span class="costs-bars__who">
                        <strong>{r.name}</strong> <span>{r.role}</span>
                      </span>
                      <span class="costs-bar" aria-hidden="true">
                        <span style={{ width: `${(r.share * 100).toFixed(1)}%` }} />
                      </span>
                      <span class="costs-num">{money(r.cost)}</span>
                    </li>
                  )}
                </For>
              </ol>
              <span class="costs-note" aria-live="polite">
                {agentNote()}
              </span>
            </section>

            <section class="costs-card" aria-labelledby="model-h">
              <h2 id="model-h" class="costs-h2">
                By model
              </h2>
              <Show when={byModel().length} fallback={<span class="costs-note">No model has been paid for yet.</span>}>
                <ol class="costs-models">
                  <For each={byModel()}>
                    {(m) => (
                      <li>
                        <span class="costs-models__line">
                          <span>
                            <strong>{m.name}</strong> <span class="costs-muted">{m.who}</span>
                          </span>
                          <span class="costs-num">{money(m.cost)}</span>
                        </span>
                        <span class="costs-bar" aria-hidden="true">
                          <span style={{ width: `${(m.share * 100).toFixed(1)}%` }} />
                        </span>
                        <span class="costs-note">{m.note}</span>
                      </li>
                    )}
                  </For>
                </ol>
              </Show>
            </section>
          </div>

          <section class="costs-card costs-card--flush" aria-labelledby="task-h">
            <div class="costs-card__head costs-card__head--pad">
              <h2 id="task-h" class="costs-h2">
                By task
              </h2>
              <a class="costs-link" href={hashHref(ROUTES.board)}>
                Open the board
              </a>
            </div>
            <div class="costs-table-wrap">
              <table class="costs-table">
                <thead>
                  <tr>
                    <th scope="col">Task</th>
                    <th scope="col">Owner</th>
                    <th scope="col">Status</th>
                    <th scope="col" class="num">
                      Rework
                    </th>
                    <th scope="col" class="num">
                      Cost
                    </th>
                  </tr>
                </thead>
                <tbody>
                  <For
                    each={byTask()}
                    fallback={
                      <tr>
                        <td colSpan={5} class="costs-empty">
                          No task has cost anything yet.
                        </td>
                      </tr>
                    }
                  >
                    {(k) => (
                      <tr>
                        <td>
                          <span class="costs-key">{k.key}</span> {k.title}
                        </td>
                        <td class="costs-owner">{k.owner}</td>
                        <td>
                          <span class="costs-status" data-tone={k.status.tone}>
                            {k.status.label}
                          </span>
                        </td>
                        <td class="num" data-alarm={k.rework >= 3 ? 'true' : undefined}>
                          {k.rework}
                        </td>
                        <td class="num">{money(k.cost)}</td>
                      </tr>
                    )}
                  </For>
                </tbody>
              </table>
            </div>
          </section>
        </div>

        <aside class="costs-aside" aria-label="Limits and ledger">
          <section class="costs-card" aria-labelledby="caps-h">
            <h2 id="caps-h" class="costs-h2">
              Circuit breakers
            </h2>
            <dl class="costs-dl">
              <div>
                <dt>Project cap</dt>
                <dd class="costs-num costs-num--strong">{money(limit())}</dd>
              </div>
              <div>
                <dt>Daily cap</dt>
                <dd>
                  <Show when={b()?.daily_cap_usd} fallback="Off">
                    <span class="costs-num">
                      {money(b()!.daily_cap_usd!)} · {money(b()!.spent_today_usd)} today
                    </span>
                  </Show>
                </dd>
              </div>
              <div>
                <dt>Warn at</dt>
                <dd class="costs-num">
                  {percent(warnFraction())} · {money(warnAt())}
                </dd>
              </div>
              <div>
                <dt>Pause everyone at</dt>
                <dd class="costs-num">100% · {money(limit())}</dd>
              </div>
              <div>
                <dt>Per-task caps</dt>
                <dd>
                  <Show when={caps()} fallback="…">
                    {(list) => (list().length ? list().map((c) => `${c.name} · ${money(c.cap)}`).join(', ') : 'None')}
                  </Show>
                </dd>
              </div>
              <div>
                <dt>Rework loop stop</dt>
                <dd>After {plural(office.settings?.max_rework_cycles ?? 3, 'round')}</dd>
              </div>
            </dl>
            <p class="costs-note">A paused agent finishes its current step, keeps its context and costs nothing until you resume it. No tool call is repeated.</p>
            <Button block onClick={() => overlays.openDialog('limits')}>
              Edit limits
            </Button>
          </section>

          <section class="costs-card" aria-labelledby="ledger-h">
            <div class="row" style={{ gap: '8px' }}>
              <h2 id="ledger-h" class="costs-h2">
                Ledger
              </h2>
              <Show when={conn().status === 'open'} fallback={<span class="costs-live" data-off="true">Offline</span>}>
                <span class="costs-live">
                  <span aria-hidden="true" />
                  Live
                </span>
              </Show>
            </div>
            <ol class="costs-ledger" aria-live="off">
              <For each={ledger().slice(0, shown())} fallback={<li class="costs-note">No model calls yet.</li>}>
                {(l) => (
                  <li>
                    <span class="costs-ledger__line">
                      <span>
                        <span class="costs-key">{clockSeconds(l.timestamp)}</span> <strong>{office.agents[l.agent_id]?.name ?? 'Someone'}</strong>{' '}
                        <span class="costs-ledger__model">{ledgerModel(l)}</span>
                      </span>
                      <span class="costs-num">{money(l.cost_usd)}</span>
                    </span>
                    <span class="costs-ledger__tokens">{ledgerTokens(l)}</span>
                  </li>
                )}
              </For>
            </ol>
            <Show when={ledger().length > shown()}>
              <LinkButton onClick={() => setShown((n) => n + 20)}>Show older calls</LinkButton>
            </Show>
          </section>
        </aside>
      </div>
    </div>
  );
}
