// Team roster (plan P2.15, Team artboard): every employee with model, state, current work, done
// count and cost; bench / resume / dismiss (with the engine's consequences spelled out); Sam's
// hiring suggestion; team presets to export, apply and import.

import { createMemo, createSignal, For, Show } from 'solid-js';
import { AgentToken, StatusPill } from '../../components/product/Agent';
import { hashHref, ROUTES, useOverlays } from '../../components/shell/nav';
import { WaitForOffice } from '../../components/shell/Wait';
import { Button, IconButton } from '../../components/ui/Button';
import { EmptyState } from '../../components/ui/Feedback';
import { ConfirmDialog } from '../../components/ui/Overlay';
import { Icon } from '../../design/Icon';
import type { OfficeData } from '../../data/state';
import { listJoin, modelLabel, money, plural } from '../../lib/format';
import { saveTextFile } from '../../lib/native';
import type { Agent, AgentBlueprint, Alert, AlertAction, TeamTemplate } from '../../protocol';
import { latestBlueprint, useTemplates } from '../../stores/catalog';
import { now, office, query, request } from '../../stores/office';
import { agentActivity, agentSpend, agentsInOrder, alertsInOrder, compareTasks, isScrumMaster, shortRole, visibleState } from '../../stores/selectors';
import { toast, toastError } from '../../stores/ui';
import { useAlertActions } from '../alerts/useAlertActions';
import { freeName, fromTemplate, templateLabel } from '../hire/draft';
import './team.css';

/** What dismissing someone does, as the engine does it (`fire_or_freeze`). */
export function dismissConsequence(d: OfficeData, a: Agent): string {
  const held = Object.values(d.tasks)
    .filter((t) => t.assigned_agent_id === a.id && t.status !== 'DONE')
    .sort(compareTasks);
  const parts: string[] = [];
  if (!held.length) parts.push('Nothing is assigned to them right now.');
  else {
    const rest = held.length - 1;
    parts.push(`${held[0].key}${rest ? ` and ${plural(rest, 'more task', 'more tasks')}` : ''} ${held.length === 1 ? 'goes' : 'go'} back to the queue.`);
  }
  const others = Object.values(d.agents).filter((x) => x.id !== a.id && x.role === a.role);
  if (!others.length) parts.push(`Work routed to ${a.role} waits until you hire another ${shortRole(a)}.`);
  parts.push('Their revisions and history are kept.');
  return parts.join(' ');
}

/** What benching someone does, as the engine does it (`fire_or_freeze`): work in progress goes
 *  back to the queue, and the work queued for them waits until they are back (Team artboard:
 *  "Back from the bench · picks up TSK-117"). */
export function benchConsequence(d: OfficeData, a: Agent): string {
  const held = Object.values(d.tasks)
    .filter((t) => t.assigned_agent_id === a.id && t.status !== 'DONE')
    .sort(compareTasks);
  const started = held.filter((t) => t.status !== 'BACKLOG' && t.status !== 'READY');
  const queued = held.length - started.length;
  const parts = [`${a.name} is on the bench; benched desks cost nothing.`];
  if (started.length) {
    const rest = started.length - 1;
    parts.push(`${started[0].key}${rest ? ` and ${plural(rest, 'more task', 'more tasks')}` : ''} went back to the queue.`);
  }
  if (queued) parts.push(`${plural(queued, 'queued task waits', 'queued tasks wait')} for them.`);
  return parts.join(' ');
}

/** Tasks an agent finished. */
export function doneCount(d: OfficeData, agentId: string): number {
  return Object.values(d.tasks).filter((t) => t.status === 'DONE' && t.assigned_agent_id === agentId).length;
}

/** The roles of a starter team nobody holds yet. */
export function missingRoles(d: OfficeData, team: TeamTemplate): string[] {
  const held = new Set(Object.values(d.agents).map((a) => a.role));
  return team.roles.filter((r) => !held.has(r));
}

const HIRE_ACTIONS = ['HIRE_CLONE', 'HIRE_HELP'];

export default function Team() {
  return (
    <WaitForOffice needProject>
      <TeamPage />
    </WaitForOffice>
  );
}

function TeamPage() {
  const overlays = useOverlays();
  const alertActions = useAlertActions();
  const templates = useTemplates();
  const agents = createMemo(() => agentsInOrder(office));
  const [confirm, setConfirm] = createSignal<string | null>(null);
  const [busy, setBusy] = createSignal<string | null>(null);
  const [applying, setApplying] = createSignal<TeamTemplate | null>(null);
  const [tipHidden, setTipHidden] = createSignal<string | null>(null);
  let importInput!: HTMLInputElement;

  const benched = createMemo(() => agents().filter((a) => a.state === 'FROZEN' && a.frozen_reason === 'BENCHED'));
  const openDesks = createMemo(
    () => office.layout.desk_slots.filter((s) => s.id !== 'BOARD' && !Object.values(office.agents).some((a) => a.desk_slot === s.id)).length,
  );
  const summary = () => {
    const n = agents().length;
    return `${plural(n, 'employee')} · ${n - benched().length} active · ${benched().length} benched · ${plural(openDesks(), 'desk')} open`;
  };

  // Sam's staffing suggestion: a clone for a bottleneck first (the Team artboard's "Hire a clone
  // of Ravi"), else help for a stuck task.
  const tip = createMemo<{ alert: Alert; action: AlertAction } | null>(() => {
    const open = alertsInOrder(office).filter((al) => al.id !== tipHidden());
    for (const kind of HIRE_ACTIONS)
      for (const al of open) {
        const action = al.actions.find((x) => x.kind === kind);
        if (action) return { alert: al, action };
      }
    return null;
  });

  const run = async (key: string, fn: () => Promise<void>) => {
    setBusy(key);
    try {
      await fn();
    } catch (e) {
      toastError(e);
    } finally {
      setBusy(null);
    }
  };

  const bench = (a: Agent) =>
    run(`${a.id}:bench`, async () => {
      // Worked out first: the request's own events move the tasks.
      const text = benchConsequence(office, a);
      await request({ type: 'FireOrFreezeAgent', agent_id: a.id, action: 'FREEZE' });
      toast({
        text,
        undo: () => void request({ type: 'FireOrFreezeAgent', agent_id: a.id, action: 'RESUME' }).catch((e) => toastError(e)),
      });
    });
  const resume = (a: Agent) =>
    run(`${a.id}:resume`, async () => {
      await request({ type: 'FireOrFreezeAgent', agent_id: a.id, action: 'RESUME' });
      toast(`${a.name} is back and picks up queued work.`);
    });
  const dismiss = (a: Agent) =>
    run(`${a.id}:dismiss`, async () => {
      // Keep the blueprint so the toast can rehire them at the same desk.
      const saved = await latestBlueprint(a.id).catch(() => null);
      await request({ type: 'FireOrFreezeAgent', agent_id: a.id, action: 'FIRE' });
      setConfirm(null);
      toast({
        text: `${a.name} was dismissed.`,
        action: saved
          ? {
              label: 'Rehire',
              run: () =>
                void request({ type: 'HireAgent', project_id: office.project?.id ?? null, blueprint: saved.blueprint, desk_slot: a.desk_slot })
                  .then(() => toast(`${a.name} is back at desk ${a.desk_slot}.`))
                  .catch((e) => toastError(e, 'Could not rehire')),
            }
          : undefined,
        duration: 10000,
      });
    });

  const exportTeam = () =>
    run('export', async () => {
      const p = office.project;
      if (!p) return;
      const r = await query({ type: 'ExportTeamPreset', project_id: p.id, name: `${p.name} team` }, 'TeamPreset');
      if (await saveTextFile(r.file_name, r.json, 'application/json')) toast(`Exported ${plural(agents().length, 'employee')} to ${r.file_name}.`);
    });

  const importPreset = async (file: File | undefined) => {
    if (!file) return;
    await run('import', async () => {
      const p = office.project;
      if (!p) return;
      if (file.size > 2 * 1024 * 1024) throw new Error(`${file.name} is larger than 2 MB; that is not a team preset.`);
      const r = await query({ type: 'ImportTeamPreset', project_id: p.id, preset_json: await file.text() }, 'Created');
      const ids = r.id.split(',').filter(Boolean);
      toast({
        text: `Hired ${plural(ids.length, 'employee')} from ${file.name}.`,
        undo: () => void Promise.all(ids.map((id) => request({ type: 'FireOrFreezeAgent', agent_id: id, action: 'FIRE' }))).catch((e) => toastError(e)),
      });
    });
  };

  const applyTeam = (team: TeamTemplate) =>
    run(`apply:${team.key}`, async () => {
      const roles = missingRoles(office, team);
      const byKey = new Map((templates()?.roles ?? []).map((r) => [r.key, r]));
      const hired: { id: string; name: string }[] = [];
      const taken = Object.values(office.agents).map((a) => a.name);
      for (const role of roles) {
        const t = byKey.get(role);
        if (!t) continue;
        const blueprint: AgentBlueprint = fromTemplate(t, taken);
        blueprint.name = freeName(taken, blueprint.name);
        taken.push(blueprint.name);
        const r = await query({ type: 'HireAgent', project_id: office.project?.id ?? null, blueprint, desk_slot: null }, 'Created');
        hired.push({ id: r.id, name: blueprint.name });
      }
      setApplying(null);
      if (!hired.length) {
        toast(`Everyone in ${team.name} already works here.`);
        return;
      }
      toast({
        text: `Hired ${listJoin(hired.map((h) => h.name))} from ${team.name}.`,
        undo: () =>
          void Promise.all(hired.map((h) => request({ type: 'FireOrFreezeAgent', agent_id: h.id, action: 'FIRE' }))).catch((e) => toastError(e)),
      });
    });

  return (
    <div class="page" style={{ gap: '16px' }}>
      <div class="page__head">
        <div class="col" style={{ gap: '10px' }}>
          <div role="group" aria-label="Team views" class="view-toggle" style={{ 'align-self': 'flex-start' }}>
            <a href={hashHref(ROUTES.team)} aria-current="page">
              Roster
            </a>
            <a href={hashHref(ROUTES.workflow)}>Workflow</a>
          </div>
          <div>
            <h1 class="page__title">Team</h1>
            <p class="page__sub">{summary()}</p>
          </div>
        </div>
        <div class="page__actions">
          <input
            ref={importInput}
            type="file"
            accept=".json,application/json"
            class="visually-hidden"
            tabIndex={-1}
            aria-hidden="true"
            onChange={(e) => {
              void importPreset(e.currentTarget.files?.[0]);
              e.currentTarget.value = '';
            }}
          />
          <Button icon="upload" busy={busy() === 'import'} onClick={() => importInput.click()}>
            Import preset
          </Button>
          <Button icon="download" busy={busy() === 'export'} onClick={() => void exportTeam()}>
            Export team
          </Button>
          <Button variant="primary" icon="hire" onClick={() => overlays.openDialog('hire', { step: '1' })}>
            Hire agent
          </Button>
        </div>
      </div>

      <Show when={tip()}>
        {(t) => (
          <section class="team-tip" aria-label="Suggestion from Sam">
            <span class="team-tip__icon" aria-hidden="true">
              <Icon name="bottleneck" size={20} />
            </span>
            <span class="team-tip__text">
              <strong>Sam:</strong> {t().alert.message}
            </span>
            <Button size="sm" busy={!!alertActions.busy(t().alert.id)} onClick={() => void alertActions.run({ alert: t().alert, action: t().action })}>
              {t().action.label}
            </Button>
            <Button
              size="sm"
              variant="ghost"
              onClick={() => {
                const id = t().alert.id;
                setTipHidden(id);
                void request({ type: 'DismissAlert', alert_id: id }).catch((e) => toastError(e));
              }}
            >
              Dismiss
            </Button>
          </section>
        )}
      </Show>

      <Show
        when={agents().length}
        fallback={
          <EmptyState
            icon="team"
            title="Nobody works here yet"
            action={
              <Button variant="primary" icon="hire" onClick={() => overlays.openDialog('hire', { step: '1' })}>
                Hire agent
              </Button>
            }
          >
            Hire from a template, apply a starter team below or import a preset.
          </EmptyState>
        }
      >
        <section class="team-table" aria-label="Employees">
          <table class="table">
            <thead>
              <tr>
                <th scope="col" style={{ 'padding-left': '16px' }}>
                  Employee
                </th>
                <th scope="col">Role key</th>
                <th scope="col">Model · fallback</th>
                <th scope="col">Status</th>
                <th scope="col">Now</th>
                <th scope="col" class="num">
                  Done
                </th>
                <th scope="col" class="num">
                  Cost
                </th>
                <th scope="col" class="num" style={{ 'padding-right': '16px' }}>
                  Actions
                </th>
              </tr>
            </thead>
            <tbody>
              <For each={agents()}>
                {(a) => {
                  const v = () => visibleState(a);
                  const fixed = () => isScrumMaster(a);
                  const isBenched = () => a.state === 'FROZEN' && a.frozen_reason === 'BENCHED';
                  return (
                    <>
                      <tr data-confirm={confirm() === a.id ? 'true' : undefined} data-dim={isBenched() ? 'true' : undefined}>
                        <td style={{ 'padding-left': '16px' }}>
                          <span class="team-who">
                            <AgentToken agent={a} size={34} />
                            <span class="col" style={{ 'min-width': 0 }}>
                              <span class="team-who__name">{a.name}</span>
                              <span class="team-who__title">{a.title}</span>
                            </span>
                          </span>
                        </td>
                        <td class="team-key">{a.role}</td>
                        <td>
                          <span class="col">
                            <span>{modelLabel(a.primary_model)}</span>
                            <span class="team-muted">{a.fallback_model ? modelLabel(a.fallback_model) : fixed() ? 'Rules run without a model' : 'No fallback'}</span>
                          </span>
                        </td>
                        <td>
                          <StatusPill state={v()} />
                        </td>
                        <td class="team-now">{isBenched() ? 'Benched by you · costs nothing' : agentActivity(office, a, now())}</td>
                        <td class="num">{fixed() ? '—' : doneCount(office, a.id)}</td>
                        <td class="num">{money(agentSpend(office, a.id))}</td>
                        <td style={{ 'padding-right': '16px' }}>
                          <span class="team-actions">
                            <IconButton icon="inspect" label={`Inspect ${a.name}’s desk`} onClick={() => overlays.inspect(a.id)} />
                            <IconButton icon="edit" label={`Edit ${a.name}`} onClick={() => overlays.openDialog('hire', { step: '1', edit: a.id })} />
                            <Show when={!fixed()}>
                              <Show
                                when={isBenched()}
                                fallback={
                                  <IconButton icon="pause" label={`Bench ${a.name}`} disabled={!!busy()} onClick={() => void bench(a)} />
                                }
                              >
                                <IconButton icon="play" label={`Resume ${a.name}`} disabled={!!busy()} onClick={() => void resume(a)} />
                              </Show>
                              <IconButton
                                icon="dismiss"
                                label={`Dismiss ${a.name}`}
                                aria-expanded={confirm() === a.id}
                                onClick={() => setConfirm(confirm() === a.id ? null : a.id)}
                              />
                            </Show>
                          </span>
                        </td>
                      </tr>
                      <Show when={confirm() === a.id}>
                        <tr class="team-confirm">
                          <td colSpan={8}>
                            <span class="team-confirm__body" role="alert">
                              <span class="team-confirm__text">
                                <strong>Dismiss {a.name}?</strong> {dismissConsequence(office, a)}
                              </span>
                              <Button size="sm" data-autofocus onClick={() => setConfirm(null)}>
                                Keep {a.name}
                              </Button>
                              <Button size="sm" variant="danger" busy={busy() === `${a.id}:dismiss`} onClick={() => void dismiss(a)}>
                                Dismiss {a.name}
                              </Button>
                            </span>
                          </td>
                        </tr>
                      </Show>
                    </>
                  );
                }}
              </For>
            </tbody>
          </table>
        </section>
      </Show>

      <section class="col" style={{ gap: '10px' }} aria-labelledby="presets-h">
        <div class="row" style={{ gap: '8px', 'align-items': 'baseline' }}>
          <h2 id="presets-h" class="team-h2">
            Team presets
          </h2>
          <span class="team-muted">Employees, prompts, models and routes in one .office-team.json</span>
        </div>
        <div class="preset-grid">
          <div class="preset-card">
            <span class="preset-card__icon" aria-hidden="true">
              <Icon name="team" size={20} />
            </span>
            <span class="preset-card__text">
              <span class="preset-card__name">This team</span>
              <span class="team-muted">
                {office.project?.name} · {plural(agents().length, 'employee')}
              </span>
            </span>
            <Button size="sm" busy={busy() === 'export'} onClick={() => void exportTeam()}>
              Export
            </Button>
          </div>
          <For each={templates()?.teams ?? []}>
            {(t) => {
              const missing = () => missingRoles(office, t);
              return (
                <div class="preset-card">
                  <span class="preset-card__icon" aria-hidden="true">
                    <Icon name="workflow" size={20} />
                  </span>
                  <span class="preset-card__text">
                    <span class="preset-card__name">{t.name}</span>
                    <span class="team-muted" title={t.description}>
                      {plural(t.roles.length, 'role')} ·{' '}
                      {missing().length ? plural(missing().length, 'new desk', 'new desks') : 'all on your team'}
                    </span>
                  </span>
                  <Button size="sm" disabled={!missing().length} busy={busy() === `apply:${t.key}`} onClick={() => setApplying(t)}>
                    Apply
                  </Button>
                </div>
              );
            }}
          </For>
          <div class="preset-card">
            <span class="preset-card__icon" aria-hidden="true">
              <Icon name="upload" size={20} />
            </span>
            <span class="preset-card__text">
              <span class="preset-card__name">A preset file</span>
              <span class="team-muted">Hires everyone in it; names that clash get a number</span>
            </span>
            <Button size="sm" busy={busy() === 'import'} onClick={() => importInput.click()}>
              Import
            </Button>
          </div>
        </div>
      </section>

      <Show when={applying()}>
        {(t) => {
          const roles = missingRoles(office, t());
          return (
            <ConfirmDialog
              title={`Apply ${t().name}?`}
              tone="primary"
              body={`This hires ${plural(roles.length, 'employee')} (${listJoin(roles.map(templateLabel))}) from the starter templates. Desks are free until work reaches them.`}
              confirmLabel={`Hire ${roles.length}`}
              busy={busy() === `apply:${t().key}`}
              onCancel={() => setApplying(null)}
              onConfirm={() => void applyTeam(t())}
            />
          );
        }}
      </Show>
      <alertActions.Host />
    </div>
  );
}
