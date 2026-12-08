// Hire wizard (plan P2.14; Hire-Identity … Hire-Tools): a 1080 px dialog over the current page,
// `?dialog=hire&step=1..5`. It drafts an `AgentBlueprint` in five steps, autosaves the draft
// locally ("nothing is spent until the desk is filled") and ends in `HireAgent`. With
// `?edit=<agent>` the same steps edit an existing employee through `UpdateAgentBlueprint`.

import { createEffect, createMemo, createSignal, Match, on, onCleanup, onMount, Show, Switch, untrack } from 'solid-js';
import { createStore, reconcile, unwrap } from 'solid-js/store';
import { useOverlays } from '../../components/shell/nav';
import { Button, IconButton } from '../../components/ui/Button';
import { Notice, Skeleton } from '../../components/ui/Feedback';
import { StepTabs } from '../../components/ui/Nav';
import { ConfirmDialog, Dialog } from '../../components/ui/Overlay';
import { deskOrder } from '../../data/state';
import { clock } from '../../lib/format';
import { saveTextFile } from '../../lib/native';
import type { Agent, AgentBlueprint, AgentRevision } from '../../protocol';
import { latestBlueprint, loadTemplates, useSettings, useTemplates } from '../../stores/catalog';
import { CommandError, hydrated, office, query, request } from '../../stores/office';
import { toast, toastError } from '../../stores/ui';
import { insertionKey, type HireCtx } from './context';
import {
  blankBlueprint,
  changedSteps,
  clearDraft,
  cloneBlueprint,
  editNote,
  firstInvalidStep,
  freeName,
  fromTemplate,
  insertionCandidates,
  loadDraft,
  rewire,
  saveDraft,
  SCRUM_TINT,
  seatPhrase,
  STEP_LABELS,
  stepErrors,
  templateFile,
  templateLabel,
  TINTS,
  type StepErrors,
} from './draft';
import StepIdentity from './StepIdentity';
import StepModel from './StepModel';
import StepPrompt from './StepPrompt';
import StepRouting from './StepRouting';
import StepTools from './StepTools';
import './hire.css';

/**
 * Errors worth showing before the first Next: they explain themselves while typing. A text
 * field's shows once something is typed in it; an empty one waits for Next.
 */
const LIVE_ERRORS = ['name', 'role_key', 'tint'];

export default function HireWizard() {
  const o = useOverlays();
  // The opening parameters are read once; `step` stays live.
  const editId = untrack(() => o.params.edit) ?? null;
  const cloneId = untrack(() => o.params.clone) ?? null;
  const roleParam = untrack(() => o.params.role) ?? null;
  const slotParam = untrack(() => o.params.slot) ?? null;
  const mode: HireCtx['mode'] = editId ? 'edit' : 'new';
  const projectId = () => office.project?.id ?? null;

  const [phase, setPhase] = createSignal<'loading' | 'ready' | 'error'>('loading');
  const [loadError, setLoadError] = createSignal<string | null>(null);
  const [draft, setDraft] = createStore<AgentBlueprint>(blankBlueprint());
  const [original, setOriginal] = createSignal<AgentBlueprint | null>(null);
  const [revisions, setRevisions] = createSignal<AgentRevision[]>([]);
  const [templateKey, setTemplateKey] = createSignal<string | null>(null);
  const [origin, setOrigin] = createSignal('Blank');
  const [seat, setSeat] = createSignal<string | null>(slotParam);
  const [savedAt, setSavedAt] = createSignal<number | null>(null);
  const [restoredAt, setRestoredAt] = createSignal<number | null>(null);
  const [attempted, setAttempted] = createSignal<ReadonlySet<number>>(new Set());
  const [serverError, setServerError] = createSignal<{ field: string; message: string } | null>(null);
  const [insertions, setInsertions] = createSignal<ReadonlySet<string>>(new Set());
  const [blueprints, setBlueprints] = createSignal<Record<string, AgentBlueprint>>({});
  const [busy, setBusy] = createSignal(false);
  const [confirmClose, setConfirmClose] = createSignal(false);
  let initialJson = '';
  let body: HTMLDivElement | undefined;

  const settings = useSettings();
  const templates = useTemplates();

  const agent = (): Agent | null => (editId ? (office.agents[editId] ?? null) : null);
  const team = createMemo<Agent[]>(() =>
    Object.values(office.agents)
      .filter((a) => !a.dismissed_at && a.id !== editId)
      .sort((a, b) => deskOrder(a.desk_slot) - deskOrder(b.desk_slot)),
  );
  const takenNames = createMemo(() => team().map((a) => a.name));
  const slots = createMemo(() =>
    office.layout.desk_slots.filter((s) => s.id !== 'BOARD').sort((a, b) => deskOrder(a.id) - deskOrder(b.id)),
  );
  const step = () => o.step();
  const who = () => draft.name.trim() || 'this employee';

  // ------------------------------------------------------------------ opening the draft

  const startFrom = (b: AgentBlueprint, from: string, key: string | null) => {
    setDraft(reconcile(b));
    setOrigin(from);
    setTemplateKey(key);
  };

  onMount(async () => {
    try {
      if (editId) {
        const r = await query({ type: 'GetRevisions', agent_id: editId }, 'Revisions');
        const sorted = [...r.revisions].sort((a, b) => b.rev - a.rev);
        const current = sorted.find((x) => x.rev === office.agents[editId]?.current_rev) ?? sorted[0];
        if (!current) throw new Error('This employee has no saved blueprint to edit.');
        setRevisions(sorted);
        setOriginal(cloneBlueprint(current.blueprint));
        startFrom(cloneBlueprint(current.blueprint), `v${current.rev}`, null);
        setSeat(office.agents[editId]?.desk_slot ?? current.blueprint.avatar_config.desk_slot ?? null);
      } else if (cloneId) {
        const { blueprint } = await latestBlueprint(cloneId);
        const b = cloneBlueprint(blueprint);
        b.name = freeName(takenNames());
        b.avatar_config.desk_slot = null;
        if (b.avatar_config.badge_color.toUpperCase() === SCRUM_TINT) b.avatar_config.badge_color = TINTS[1].hex;
        startFrom(b, `Clone of ${office.agents[cloneId]?.name ?? blueprint.name}`, null);
      } else if (roleParam) {
        const t = await loadTemplates().catch(() => null);
        const tpl = t?.roles.find((r) => r.key === roleParam);
        const holder = team().find((a) => a.role === roleParam);
        if (tpl) startFrom(fromTemplate(tpl, takenNames()), templateLabel(tpl.key), tpl.key);
        else if (holder) {
          // A custom role with no template: start from the person who holds it today.
          const b = cloneBlueprint((await latestBlueprint(holder.id)).blueprint);
          b.name = freeName(takenNames());
          b.avatar_config.desk_slot = null;
          startFrom(b, `Clone of ${holder.name}`, null);
        } else {
          const b = blankBlueprint();
          b.name = freeName(takenNames());
          b.role_key = roleParam;
          startFrom(b, 'Blank', null);
        }
      } else {
        const pid = projectId();
        const stored = pid ? loadDraft(pid) : null;
        if (stored) {
          startFrom(stored.blueprint, stored.template ? templateLabel(stored.template) : 'Blank', stored.template);
          if (!slotParam && stored.blueprint.avatar_config.desk_slot) setSeat(stored.blueprint.avatar_config.desk_slot);
          setRestoredAt(stored.savedAt);
          setSavedAt(stored.savedAt);
        } else {
          const b = blankBlueprint();
          b.name = freeName(takenNames());
          startFrom(b, 'Blank', null);
        }
      }
      if (mode === 'new' && !slotParam && draft.avatar_config.desk_slot) setSeat(draft.avatar_config.desk_slot);
      initialJson = JSON.stringify(unwrap(draft));
      setPhase('ready');
    } catch (e) {
      setLoadError(e instanceof Error ? e.message : String(e));
      setPhase('error');
    }
  });

  // Colleagues' blueprints feed routing (insertions, previews); refreshed when a revision changes.
  createEffect(
    on(
      () => team().map((a) => `${a.id}@${a.current_rev}`).join(','),
      () => {
        const members = team();
        void Promise.all(
          members.map(async (a) => {
            try {
              return [a.id, (await latestBlueprint(a.id)).blueprint] as const;
            } catch {
              return null;
            }
          }),
        ).then((pairs) => {
          const out: Record<string, AgentBlueprint> = {};
          for (const p of pairs) if (p) out[p[0]] = p[1];
          setBlueprints(out);
        });
      },
    ),
  );

  // Autosave (new hires only): a local draft, never the daemon.
  let saveTimer: ReturnType<typeof setTimeout> | undefined;
  createEffect(
    on(
      () => [JSON.stringify(draft), seat(), templateKey()] as const,
      ([json]) => {
        if (phase() !== 'ready' || mode === 'edit') return;
        const pid = projectId();
        if (!pid || json === initialJson) return;
        clearTimeout(saveTimer);
        saveTimer = setTimeout(() => {
          const at = Date.now();
          const blueprint = cloneBlueprint(unwrap(draft));
          blueprint.avatar_config.desk_slot = seat();
          saveDraft(pid, { blueprint, template: templateKey(), savedAt: at });
          setSavedAt(at);
        }, 400);
      },
    ),
  );
  onCleanup(() => clearTimeout(saveTimer));

  // A daemon error belongs to the draft it was about.
  createEffect(on(() => JSON.stringify(draft), () => setServerError(null), { defer: true }));

  // ------------------------------------------------------------------ steps and errors

  const scrumMaster = () => !!agent()?.is_fixed;
  const errorsOf = (s: number): StepErrors => stepErrors(s, draft, takenNames(), { scrumMaster: scrumMaster() });
  const visibleErrors = createMemo<StepErrors>(() => {
    const s = step();
    const all = errorsOf(s);
    const typed = (k: string) => (k === 'name' ? !!draft.name.trim() : k === 'role_key' ? !!draft.role_key.trim() : true);
    const shown: StepErrors = attempted().has(s)
      ? { ...all }
      : Object.fromEntries(Object.entries(all).filter(([k]) => LIVE_ERRORS.includes(k) && typed(k)));
    const se = serverError();
    if (se) shown[se.field] = se.message;
    return shown;
  });
  const changed = createMemo(() => (original() ? changedSteps(original()!, draft) : new Set<number>()));
  const dirty = createMemo(() => (mode === 'edit' ? changed().size > 0 : false));

  const markAttempted = (s: number) => setAttempted((prev) => new Set([...prev, s]));
  const focusFirstError = () =>
    queueMicrotask(() => body?.querySelector<HTMLElement>('[aria-invalid="true"], .field__error')?.scrollIntoView({ block: 'center' }));

  const goStep = (n: number) => {
    o.setStep(Math.max(1, Math.min(5, n)));
    queueMicrotask(() => body?.scrollTo({ top: 0 }));
  };
  const next = () => {
    const s = step();
    if (Object.keys(errorsOf(s)).length) {
      markAttempted(s);
      focusFirstError();
      return;
    }
    goStep(s + 1);
  };

  const close = () => {
    if (dirty() && !busy()) {
      setConfirmClose(true);
      return;
    }
    o.closeDialog();
  };

  // ------------------------------------------------------------------ templates

  const applyTemplate = (key: string | null) => {
    const typedName = draft.name.trim();
    const defaultNames = new Set((templates()?.roles ?? []).map((r) => r.blueprint.name.toLowerCase()));
    let b: AgentBlueprint;
    if (key === null) b = blankBlueprint();
    else {
      const tpl = templates()?.roles.find((r) => r.key === key);
      if (!tpl) return;
      b = fromTemplate(tpl, takenNames());
    }
    // A name you typed yourself survives a template change; a template's default name does not.
    if (typedName && !defaultNames.has(typedName.toLowerCase()) && !takenNames().some((n) => n.toLowerCase() === typedName.toLowerCase())) {
      b.name = typedName;
    } else if (!b.name) b.name = freeName(takenNames());
    startFrom(b, key ? templateLabel(key) : 'Blank', key);
    setInsertions(new Set<string>());
    setAttempted(new Set<number>());
  };

  const startOver = () => {
    const pid = projectId();
    if (pid) clearDraft(pid);
    const b = blankBlueprint();
    b.name = freeName(takenNames());
    startFrom(b, 'Blank', null);
    setSeat(slotParam);
    setRestoredAt(null);
    setSavedAt(null);
    setInsertions(new Set<string>());
    setAttempted(new Set<number>());
    initialJson = JSON.stringify(unwrap(draft));
  };

  // ------------------------------------------------------------------ submit

  const finalBlueprint = (): AgentBlueprint => {
    const b = cloneBlueprint(unwrap(draft));
    b.name = b.name.trim();
    b.title = b.title.trim();
    b.role_key = b.role_key.trim().toUpperCase();
    b.avatar_config.desk_slot = mode === 'edit' ? (agent()?.desk_slot ?? b.avatar_config.desk_slot) : seat();
    return b;
  };

  /** Applies the accepted "put X between A and B" rewires; returns what to roll back on undo. */
  const applyInsertions = async (role: string, name: string): Promise<{ agentId: string; prevRev: number }[]> => {
    const valid = new Set(insertionCandidates(draft, team(), blueprints()).map((c) => insertionKey(c.upstream.id, c.routeIndex)));
    const done: { agentId: string; prevRev: number }[] = [];
    for (const key of insertions()) {
      if (!valid.has(key)) continue;
      const [agentId, idx] = key.split(':');
      const bp = blueprints()[agentId];
      const up = office.agents[agentId];
      const route = bp?.collaboration_topology.hands_off_to[Number(idx)];
      if (!bp || !up || !route) continue;
      try {
        await request({
          type: 'UpdateAgentBlueprint',
          agent_id: agentId,
          blueprint: rewire(bp, Number(idx), role),
          note: `Routes ${route.condition} work to ${name} instead of ${route.target_role}`,
        });
        done.push({ agentId, prevRev: up.current_rev });
      } catch (e) {
        toastError(e, `Could not reroute ${up.name}`);
      }
    }
    return done;
  };

  const undoHire = async (id: string, name: string, rewired: { agentId: string; prevRev: number }[]) => {
    try {
      for (const r of rewired) await request({ type: 'RollbackAgentRevision', agent_id: r.agentId, rev: r.prevRev });
      await request({ type: 'FireOrFreezeAgent', agent_id: id, action: 'FIRE' });
      toast(`${name} was not hired. The desk is free again.`);
    } catch (e) {
      toastError(e, 'Could not undo the hire');
    }
  };

  const fail = (e: unknown) => {
    const message = e instanceof Error ? e.message : String(e);
    const code = e instanceof CommandError ? e.code : null;
    if (code === 'ERR_CYCLIC_DEPENDENCY') {
      setServerError({ field: 'routes', message });
      goStep(3);
    } else if (code === 'ERR_CONFLICT' && /works here|name/i.test(message)) {
      setServerError({ field: 'name', message });
      goStep(1);
    } else if (/scrum master/i.test(message)) {
      setServerError({ field: /navy|tint/i.test(message) ? 'tint' : 'role_key', message });
      goStep(1);
    } else if (/desk|slot|seat/i.test(message)) {
      setServerError({ field: 'seat', message });
      goStep(1);
    } else toastError(e, mode === 'edit' ? 'Could not save' : 'Could not hire');
  };

  const submit = async () => {
    const bad = firstInvalidStep(draft, takenNames(), { scrumMaster: scrumMaster() });
    if (bad) {
      markAttempted(bad);
      goStep(bad);
      focusFirstError();
      return;
    }
    const b = finalBlueprint();
    setBusy(true);
    setServerError(null);
    try {
      if (mode === 'edit' && editId) {
        const prevRev = agent()?.current_rev ?? null;
        const r = await query({ type: 'UpdateAgentBlueprint', agent_id: editId, blueprint: b, note: editNote(original() ?? b, b) }, 'Created');
        const rev = Number(/@v(\d+)$/.exec(r.id)?.[1]) || null;
        await applyInsertions(b.role_key, b.name);
        o.closeDialog();
        toast({
          text: `Saved ${b.name}${rev ? ` v${rev}` : ''}. The next turn uses it.`,
          tone: 'success',
          undo: prevRev
            ? () =>
                void request({ type: 'RollbackAgentRevision', agent_id: editId, rev: prevRev })
                  .then(() => toast(`${b.name} is back on v${prevRev}.`))
                  .catch((e) => toastError(e, 'Could not roll back'))
            : undefined,
        });
        return;
      }
      const pid = projectId();
      const r = await query({ type: 'HireAgent', project_id: pid, blueprint: b, desk_slot: seat() }, 'Created');
      const rewired = await applyInsertions(b.role_key, b.name);
      if (pid) clearDraft(pid);
      o.closeDialog();
      // The desk as the wizard named it ("desk A3", "wing 1, seat 1"), from where the office put them.
      const desk = slots().find((s) => s.id === (office.agents[r.id]?.desk_slot ?? seat()));
      toast({
        text: `${b.name} joined the team${desk ? ` at ${seatPhrase(desk, slots().filter((s) => s.wing > 0))}` : ''}. Idle until work arrives.`,
        undo: () => void undoHire(r.id, b.name, rewired),
      });
    } catch (e) {
      fail(e);
    } finally {
      setBusy(false);
    }
  };

  const saveTemplate = async () => {
    const f = templateFile(finalBlueprint());
    const dir = settings.data()?.settings.data_dir;
    try {
      const ok = await saveTextFile(f.fileName, f.json, 'application/json', dir ? `${dir}/templates/roles` : undefined);
      if (ok) toast(`Saved ${f.fileName}. Templates in ~/.virtual-office/templates/roles show up in step 1.`);
    } catch (e) {
      toastError(e, 'Could not save the template');
    }
  };

  // ------------------------------------------------------------------ context for the steps

  const ctx: HireCtx = {
    draft,
    setDraft,
    mode,
    agent,
    original,
    revisions,
    templateKey,
    origin,
    applyTemplate,
    seat,
    setSeat,
    slots,
    errors: visibleErrors,
    serverError,
    team,
    blueprints,
    takenNames,
    settings: settings.data,
    templates,
    insertions,
    setInsertion: (key, on) =>
      setInsertions((prev) => {
        const nextSet = new Set(prev);
        if (on) nextSet.add(key);
        else nextSet.delete(key);
        return nextSet;
      }),
    goStep,
    close,
    versionLabel: () => `v${mode === 'edit' ? (agent()?.current_rev ?? revisions()[0]?.rev ?? 0) + 1 : 1} · draft`,
    who,
  };

  // ------------------------------------------------------------------ frame

  const title = () => (mode === 'edit' ? `Edit ${original()?.name ?? agent()?.name ?? 'employee'}` : 'Hire an employee');
  const subtitle = () => {
    if (phase() !== 'ready') return mode === 'edit' ? 'Loading the current blueprint…' : 'Preparing a draft…';
    if (mode === 'edit') {
      const n = changed().size;
      return `${draft.name || 'Unnamed'} · ${draft.title || 'No title'} · ${
        n ? `saving creates ${ctx.versionLabel().replace(' · draft', '')}; the next turn uses it` : `on v${agent()?.current_rev ?? '?'}, nothing changed yet`
      }`;
    }
    const saved = savedAt() ? `Draft saved ${clock(savedAt())}` : 'Draft not saved yet';
    if (step() === 1) return `${saved} · nothing is spent until the desk is filled`;
    return `${draft.name || 'Unnamed'} · ${draft.title || 'No title'} · ${saved.charAt(0).toLowerCase()}${saved.slice(1)}`;
  };

  const steps = createMemo(() =>
    STEP_LABELS.map((label, i) => {
      const n = i + 1;
      const done = mode === 'edit' ? changed().has(n) : n < step() && Object.keys(errorsOf(n)).length === 0;
      return { n, label, done };
    }),
  );
  const nextLabel = () => {
    const s = step();
    if (s >= 5) return null;
    const short = ['', 'Prompt & duties', 'Collaboration', 'Model & cost', 'Tools & permissions'];
    return `Next: ${short[s]}`;
  };

  const head = (
    <div class="hire-head">
      <div class="grow" style={{ 'min-width': 0 }}>
        <h2 class="hire-head__title">{title()}</h2>
        <p class="hire-head__sub" aria-live="polite">
          {subtitle()}
        </p>
      </div>
      <IconButton icon="close" label={mode === 'edit' ? 'Close without saving' : 'Close without hiring'} iconSize={20} onClick={close} />
    </div>
  );

  return (
    <>
      <Show
        when={hydrated() && office.project}
        fallback={
          <Dialog title="Hire an employee" size="confirm" onClose={() => o.closeDialog()}>
            <Show when={hydrated()} fallback={<Skeleton height="120px" />}>
              <Notice tone="info" title="Start a project first.">
                Employees belong to a project. Open your desk, write a brief and start one; then hire.
              </Notice>
              <div class="row" style={{ 'justify-content': 'flex-end', 'margin-top': '14px' }}>
                <Button variant="primary" onClick={() => o.go('/desk')}>
                  Go to your desk
                </Button>
              </div>
            </Show>
          </Dialog>
        }
      >
        <Dialog
          title={title()}
          size="editor"
          onClose={close}
          dismissOnScrim={false}
          head={head}
          bodyClass="hire-dialog-body"
          footer={
            <Show when={phase() === 'ready'}>
              <Button variant="ghost" onClick={() => void saveTemplate()} title="Download this blueprint as a role template">
                Save as template
              </Button>
              <span class="hire-foot__step" aria-live="polite">
                Step {step()} of 5
              </span>
              <Show
                when={step() > 1}
                fallback={
                  <Button variant="secondary" onClick={close}>
                    Cancel
                  </Button>
                }
              >
                <Button variant="secondary" onClick={() => goStep(step() - 1)}>
                  Back
                </Button>
              </Show>
              <Show when={nextLabel()}>
                {(l) => (
                  <Button variant={mode === 'edit' ? 'secondary' : 'primary'} trailingIcon="next" onClick={next}>
                    {l()}
                  </Button>
                )}
              </Show>
              <Show when={mode === 'edit' || step() === 5}>
                <Button variant="primary" busy={busy()} onClick={() => void submit()} data-testid="hire-submit">
                  {mode === 'edit' ? `Save ${ctx.versionLabel().replace(' · draft', '')}` : `Hire ${draft.name.trim() || 'employee'}`}
                </Button>
              </Show>
            </Show>
          }
        >
          <StepTabs
            label="Hiring steps"
            current={step()}
            steps={steps()}
            onChange={(n) => (phase() === 'ready' ? goStep(n) : undefined)}
          />
          <div class="hire-body" ref={body}>
            <Switch>
              <Match when={phase() === 'loading'}>
                <div class="hire-grid" aria-busy="true">
                  <div class="hire-main">
                    <Skeleton height="32px" width="60%" />
                    <Skeleton height="38px" />
                    <Skeleton height="38px" />
                    <Skeleton height="120px" />
                  </div>
                  <div class="hire-aside">
                    <Skeleton height="200px" />
                  </div>
                </div>
              </Match>
              <Match when={phase() === 'error'}>
                <Notice tone="error" title={mode === 'edit' ? 'Could not open this employee.' : 'Could not start the draft.'} role="alert">
                  {loadError()}
                </Notice>
              </Match>
              <Match when={phase() === 'ready'}>
                <Show when={restoredAt() && mode === 'new'}>
                  <Notice
                    tone="info"
                    class="hire-restored"
                    action={
                      <button type="button" class="link" onClick={startOver}>
                        Start over
                      </button>
                    }
                  >
                    Picked up your draft from {clock(restoredAt())}.
                  </Notice>
                </Show>
                <Switch>
                  <Match when={step() === 1}>
                    <StepIdentity ctx={ctx} />
                  </Match>
                  <Match when={step() === 2}>
                    <StepPrompt ctx={ctx} />
                  </Match>
                  <Match when={step() === 3}>
                    <StepRouting ctx={ctx} />
                  </Match>
                  <Match when={step() === 4}>
                    <StepModel ctx={ctx} />
                  </Match>
                  <Match when={step() === 5}>
                    <StepTools ctx={ctx} />
                  </Match>
                </Switch>
              </Match>
            </Switch>
          </div>
        </Dialog>
      </Show>
      <Show when={confirmClose()}>
        <ConfirmDialog
          title={`Discard your changes to ${original()?.name ?? 'this employee'}?`}
          body={`You changed ${editNote(original() ?? draft, draft).replace(/^Edited /, '')}. Closing now keeps ${original()?.name ?? 'them'} on v${agent()?.current_rev ?? '?'}.`}
          confirmLabel="Discard changes"
          cancelLabel="Keep editing"
          onCancel={() => setConfirmClose(false)}
          onConfirm={() => {
            setConfirmClose(false);
            o.closeDialog();
          }}
        />
      </Show>
    </>
  );
}
