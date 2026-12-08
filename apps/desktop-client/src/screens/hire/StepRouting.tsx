// Hire step 3 (Hire-Routing): receives-from, consults and hands-off rows, the "Ask me first"
// route gate, the insertion helper, a route preview, live `ValidateTopology` and the layer-3
// text a colleague will read on their next task.

import { createEffect, createMemo, createSignal, For, Index, on, onCleanup, Show } from 'solid-js';
import { AgentAvatar } from '../../components/product/Agent';
import { IconButton, LinkButton } from '../../components/ui/Button';
import { Notice } from '../../components/ui/Feedback';
import { Select, TextInput, type SelectOption } from '../../components/ui/Field';
import { Checkbox, Segmented, Switch } from '../../components/ui/Selection';
import { Icon } from '../../design/Icon';
import { humanize, listJoin } from '../../lib/format';
import type { AgentBlueprint, HandsOffTo, TopologyReport } from '../../protocol';
import { office, query } from '../../stores/office';
import { shortRole } from '../../stores/selectors';
import { insertionKey, type HireCtx } from './context';
import {
  cloneBlueprint,
  CONDITIONS,
  defaultHandoffType,
  draftLayer3,
  insertionCandidates,
  isCeoTarget,
  MODES,
  PREVIOUS_SENDER,
  rewire,
  roleLabel,
  SOURCES_SPECIAL,
  TARGETS_SPECIAL,
  TRIGGERS,
  validGlob,
} from './draft';

const CUSTOM = '__custom';

export default function StepRouting(props: { ctx: HireCtx }) {
  const c = props.ctx;
  const d = c.draft;
  const topo = () => d.collaboration_topology;

  // Roles on the floor, one option each ("Backend Dev · Ravi").
  const teamRoles = createMemo(() => {
    const seen: string[] = [];
    for (const a of c.team()) if (!seen.includes(a.role)) seen.push(a.role);
    return seen;
  });
  const label = (role: string) => roleLabel(c.team(), role, shortRole);
  const withCurrent = (opts: SelectOption[], current: string): SelectOption[] =>
    current && !opts.some((o) => o.value === current) ? [...opts, { value: current, label: humanize(current) }] : opts;
  const roleOptions = (current: string, exclude: string[] = []): SelectOption[] =>
    withCurrent(
      teamRoles()
        .filter((r) => !exclude.includes(r) || r === current)
        .map((r) => ({ value: r, label: label(r) })),
      current,
    );

  // ------------------------------------------------------------------ receives from

  const sourceOptions = (current: string) => [...SOURCES_SPECIAL.map((s) => ({ ...s })), ...roleOptions(current)];
  const addSource = () => {
    const used = topo().receives_from.map((r) => r.source_role);
    const role = teamRoles().find((r) => !used.includes(r)) ?? (used.includes('USER_DIRECT') ? 'USER_PROMPT' : 'USER_DIRECT');
    c.setDraft('collaboration_topology', 'receives_from', (list) => [...list, { source_role: role, trigger: role.startsWith('USER') ? 'MANUAL_ASSIGN' : 'ON_CODE_SUBMIT' }]);
  };

  // ------------------------------------------------------------------ consults

  const addPeer = () => {
    const used = topo().collaborates_with.map((p) => p.target_role);
    const role = teamRoles().find((r) => !used.includes(r));
    if (!role) return;
    c.setDraft('collaboration_topology', 'collaborates_with', (list) => [...list, { target_role: role, interaction_mode: 'ASK_AND_ADVISE', shared_files: [] }]);
  };
  const [fileDrafts, setFileDrafts] = createSignal<Record<number, string>>({});
  const addSharedFile = (i: number) => {
    const v = (fileDrafts()[i] ?? '').trim();
    if (!v || !validGlob(v)) return;
    c.setDraft('collaboration_topology', 'collaborates_with', i, 'shared_files', (f) => (f.includes(v) ? f : [...f, v]));
    setFileDrafts((m) => ({ ...m, [i]: '' }));
  };

  // ------------------------------------------------------------------ hands off to

  const targetOptions = (current: string): SelectOption[] => withCurrent([...roleOptions(current), ...TARGETS_SPECIAL.map((t) => ({ ...t }))], current);
  const conditionOptions = (current: string): SelectOption[] => {
    const known = CONDITIONS.some((x) => x.value === current);
    return [
      ...CONDITIONS.map((x) => ({ ...x })),
      ...(current && !known ? [{ value: current, label: humanize(current) }] : []),
      { value: CUSTOM, label: 'Another outcome…' },
    ];
  };
  const [customCond, setCustomCond] = createSignal<ReadonlySet<number>>(new Set());
  const updateRoute = (i: number, patch: Partial<HandsOffTo>) => {
    const r = topo().hands_off_to[i];
    if (!r) return;
    const next = { ...r, ...patch };
    // The handoff type follows the route until you type your own.
    if (r.handoff_type === defaultHandoffType(r.condition, r.target_role) || !r.handoff_type) {
      next.handoff_type = defaultHandoffType(next.condition, next.target_role);
    }
    c.setDraft('collaboration_topology', 'hands_off_to', i, next);
  };
  const addRoute = () => {
    const target = teamRoles().find((r) => r !== d.role_key) ?? 'DONE';
    c.setDraft('collaboration_topology', 'hands_off_to', (list) => [
      ...list,
      { condition: 'COMPLETED', target_role: target, handoff_type: defaultHandoffType('COMPLETED', target), require_human_gate: false },
    ]);
  };
  const removeAt = <K extends 'receives_from' | 'collaborates_with' | 'hands_off_to'>(key: K, i: number) =>
    c.setDraft('collaboration_topology', key, (list) => list.filter((_, j) => j !== i) as typeof list);

  // ------------------------------------------------------------------ insertion helper

  const candidates = createMemo(() => insertionCandidates(d, c.team(), c.blueprints()));
  const conditionLabel = (cond: string) => (CONDITIONS.find((x) => x.value === cond)?.label ?? humanize(cond)).toLowerCase();

  // ------------------------------------------------------------------ live validation

  const [report, setReport] = createSignal<TopologyReport | null>(null);
  const [checking, setChecking] = createSignal(false);
  const [checkError, setCheckError] = createSignal<string | null>(null);
  let seq = 0;
  let timer: ReturnType<typeof setTimeout> | undefined;
  createEffect(
    on(
      () => JSON.stringify([d.role_key, d.collaboration_topology]),
      () => {
        const pid = office.project?.id;
        clearTimeout(timer);
        if (!pid || !d.role_key.trim()) {
          // Nothing to check without a role key; a check still in flight was for the old one.
          seq++;
          setReport(null);
          setChecking(false);
          return;
        }
        setChecking(true);
        const mine = ++seq;
        timer = setTimeout(() => {
          const blueprint: AgentBlueprint = cloneBlueprint(d);
          blueprint.role_key = blueprint.role_key.trim().toUpperCase();
          query({ type: 'ValidateTopology', project_id: pid, blueprint, agent_id: c.agent()?.id ?? null }, 'Topology')
            .then((r) => {
              if (mine !== seq) return;
              setReport(r.report);
              setCheckError(null);
            })
            .catch((e) => {
              if (mine !== seq) return;
              setCheckError(e instanceof Error ? e.message : String(e));
            })
            .finally(() => mine === seq && setChecking(false));
        }, 450);
      },
    ),
  );
  onCleanup(() => clearTimeout(timer));
  const maxRework = () => office.settings?.max_rework_cycles ?? 3;
  const unfilled = createMemo(() => (report()?.unfilled_targets ?? []).filter((t) => t !== d.role_key));

  // ------------------------------------------------------------------ route preview

  const sourceAgents = createMemo(() => {
    const roles = topo().receives_from.map((r) => r.source_role);
    return c.team().filter((a) => roles.includes(a.role));
  });
  const forward = createMemo(() =>
    topo().hands_off_to.filter((r) => r.target_role !== PREVIOUS_SENDER && r.target_role.toUpperCase() !== 'DONE' && !isCeoTarget(r.target_role)),
  );
  const targetAgents = createMemo(() => {
    const roles = forward().map((r) => r.target_role);
    return c.team().filter((a) => roles.includes(a.role));
  });
  const hasRework = createMemo(() => topo().hands_off_to.some((r) => r.target_role === PREVIOUS_SENDER));
  const leftNode = createMemo(() => {
    const a = sourceAgents()[0];
    if (a) return { name: a.name, role: shortRole(a), tint: a.avatar_tint, more: sourceAgents().length - 1 };
    return { name: 'You', role: 'Assign by hand', tint: '#EFEDE7', more: 0 };
  });
  const rightNode = createMemo(() => {
    const a = targetAgents()[0];
    if (a) return { name: a.name, role: shortRole(a), tint: a.avatar_tint, more: targetAgents().length - 1 };
    if (forward().length) return { name: humanize(forward()[0].target_role), role: 'Nobody yet', tint: '#EFEDE7', more: forward().length - 1 };
    const ceo = topo().hands_off_to.some((r) => isCeoTarget(r.target_role));
    return { name: ceo ? 'You' : 'Done', role: ceo ? 'Approve' : 'Task ends', tint: '#EFEDE7', more: 0 };
  });
  const flowLabel = createMemo(() => {
    const me = c.who();
    const parts = [`${leftNode().name} hands work to ${me}.`];
    const routes = topo().hands_off_to.map((r) => {
      const to =
        r.target_role === PREVIOUS_SENDER
          ? `sends it back to ${leftNode().name} as rework`
          : r.target_role.toUpperCase() === 'DONE'
            ? 'finishes the task'
            : isCeoTarget(r.target_role)
              ? 'asks you to approve'
              : `sends it to ${label(r.target_role)}`;
      return `if ${conditionLabel(r.condition)}, ${to}`;
    });
    if (routes.length) parts.push(`${me} ${listJoin(routes, 'or')}.`);
    return parts.join(' ');
  });

  // ------------------------------------------------------------------ layer-3 preview

  /** Colleagues whose roster changes: upstream agents and anyone routing to this role. */
  const affected = createMemo(() => {
    const role = d.role_key.trim().toUpperCase();
    const ids: string[] = [];
    for (const cand of candidates()) if (c.insertions().has(insertionKey(cand.upstream.id, cand.routeIndex)) && !ids.includes(cand.upstream.id)) ids.push(cand.upstream.id);
    for (const a of c.team()) {
      const bp = c.blueprints()[a.id];
      if (bp?.collaboration_topology.hands_off_to.some((r) => r.target_role === role) && !ids.includes(a.id)) ids.push(a.id);
    }
    for (const a of sourceAgents()) if (!ids.includes(a.id)) ids.push(a.id);
    return ids.map((id) => office.agents[id]).filter(Boolean);
  });
  const [previewFor, setPreviewFor] = createSignal<string | null>(null);
  const previewAgent = createMemo(() => affected().find((a) => a.id === previewFor()) ?? affected()[0] ?? null);
  const previewText = createMemo(() => {
    const a = previewAgent();
    if (!a) return null;
    let bp = c.blueprints()[a.id];
    if (!bp) return null;
    for (const cand of candidates()) {
      if (cand.upstream.id === a.id && c.insertions().has(insertionKey(a.id, cand.routeIndex))) bp = rewire(bp, cand.routeIndex, d.role_key.trim().toUpperCase());
    }
    const roster = [
      ...c.team().map((m) => ({ name: m.name, title: m.title, role: m.role })),
      { name: d.name || 'Unnamed', title: d.title || 'No title', role: d.role_key.trim().toUpperCase() || 'ROLE_KEY' },
    ];
    return draftLayer3(bp, roster);
  });

  return (
    <div class="hire-grid">
      <div class="hire-main" style={{ gap: '14px' }}>
        {/* Receives work from */}
        <section class="route-section" aria-labelledby="in-h">
          <div class="route-section__head">
            <h3 id="in-h" class="hire-h3">
              Receives work from
            </h3>
            <LinkButton onClick={addSource}>+ Add a source</LinkButton>
          </div>
          <Index each={topo().receives_from} fallback={<p class="hire-note">Nobody sends work yet. Add yourself to assign tasks by hand.</p>}>
            {(r, i) => (
              <div class="route-row">
                <Select
                  class="route-row__grow"
                  aria-label="Who sends work"
                  options={sourceOptions(r().source_role)}
                  value={r().source_role}
                  onChange={(v) => c.setDraft('collaboration_topology', 'receives_from', i, 'source_role', v)}
                />
                <span class="route-row__word">when</span>
                <Select
                  class="route-row__grow"
                  aria-label="Trigger"
                  options={withCurrent(TRIGGERS.map((t) => ({ ...t })), r().trigger)}
                  value={r().trigger}
                  onChange={(v) => c.setDraft('collaboration_topology', 'receives_from', i, 'trigger', v)}
                />
                <IconButton icon="close" label={`Remove ${label(r().source_role)} as a source`} onClick={() => removeAt('receives_from', i)} />
              </div>
            )}
          </Index>
        </section>

        {/* Consults with */}
        <section class="route-section" aria-labelledby="peer-h">
          <div class="route-section__head">
            <h3 id="peer-h" class="hire-h3">
              Consults with <span class="hire-h3__soft">· quick questions, no handoff</span>
            </h3>
            <LinkButton onClick={addPeer} disabled={teamRoles().length === topo().collaborates_with.length}>
              + Add a colleague
            </LinkButton>
          </div>
          <Index each={topo().collaborates_with} fallback={<p class="hire-note">No consults. Colleagues can still be reached through handoffs.</p>}>
            {(p, i) => (
              <div class="route-row route-row--block">
                <Select
                  class="route-row__grow"
                  aria-label="Colleague"
                  options={roleOptions(p().target_role)}
                  value={p().target_role}
                  onChange={(v) => c.setDraft('collaboration_topology', 'collaborates_with', i, 'target_role', v)}
                />
                <Select
                  class="route-row__grow"
                  aria-label="How they work together"
                  options={withCurrent(MODES.map((m) => ({ ...m })), p().interaction_mode)}
                  value={p().interaction_mode}
                  onChange={(v) => c.setDraft('collaboration_topology', 'collaborates_with', i, 'interaction_mode', v)}
                />
                <IconButton icon="close" label={`Remove ${label(p().target_role)} from consults`} onClick={() => removeAt('collaborates_with', i)} />
                <span class="route-row__files">
                  <span class="route-row__word">Shared files</span>
                  <For each={p().shared_files}>
                    {(f) => (
                      <span class="glob-chip">
                        {f}
                        <button
                          type="button"
                          aria-label={`Stop sharing ${f}`}
                          onClick={() => c.setDraft('collaboration_topology', 'collaborates_with', i, 'shared_files', (list) => list.filter((x) => x !== f))}
                        >
                          ×
                        </button>
                      </span>
                    )}
                  </For>
                  <TextInput
                    mono
                    class="glob-input"
                    placeholder="src/api/auth/**"
                    aria-label="Add a shared file pattern"
                    value={fileDrafts()[i] ?? ''}
                    invalid={!!fileDrafts()[i] && !validGlob(fileDrafts()[i])}
                    onInput={(e) => setFileDrafts((m) => ({ ...m, [i]: e.currentTarget.value }))}
                    onKeyDown={(e) => {
                      if (e.key === 'Enter') {
                        e.preventDefault();
                        addSharedFile(i);
                      }
                    }}
                    onBlur={() => addSharedFile(i)}
                  />
                </span>
              </div>
            )}
          </Index>
        </section>

        {/* Hands off to */}
        <section class="route-section" aria-labelledby="out-h">
          <div class="route-section__head">
            <h3 id="out-h" class="hire-h3">
              Hands off to
            </h3>
            <LinkButton onClick={addRoute}>+ Add a route</LinkButton>
          </div>
          <Index each={topo().hands_off_to} fallback={<p class="hire-note">No routes: finished work ends the task. Add one to pass it on.</p>}>
            {(r, i) => {
              const custom = () => customCond().has(i);
              const gateId = `gate-${i}`;
              return (
                <div class="route-row route-row--block" data-invalid={c.errors()[`route${i}`] ? 'true' : undefined}>
                  <span class="route-row__word">If</span>
                  <Select
                    class="route-row__grow"
                    aria-label="Outcome"
                    options={conditionOptions(r().condition)}
                    value={custom() ? CUSTOM : r().condition}
                    onChange={(v) => {
                      if (v === CUSTOM) {
                        setCustomCond((s) => new Set([...s, i]));
                        return;
                      }
                      setCustomCond((s) => new Set([...s].filter((x) => x !== i)));
                      updateRoute(i, { condition: v });
                    }}
                  />
                  <Show when={custom()}>
                    <TextInput
                      mono
                      class="route-row__cond"
                      aria-label="Outcome name"
                      placeholder="VULNERABILITY_FOUND"
                      value={CONDITIONS.some((x) => x.value === r().condition) ? '' : r().condition}
                      onInput={(e) => updateRoute(i, { condition: e.currentTarget.value.toUpperCase().replace(/[^A-Z0-9_]/g, '_') })}
                    />
                  </Show>
                  <span class="route-row__arrow" aria-hidden="true">
                    <Icon name="next" size={16} />
                  </span>
                  <Select
                    class="route-row__grow"
                    aria-label="Send to"
                    options={targetOptions(r().target_role)}
                    value={r().target_role}
                    onChange={(v) => updateRoute(i, { target_role: v })}
                  />
                  <span class="route-row__gate">
                    <span id={gateId}>Ask me first</span>
                    <Switch decision checked={r().require_human_gate} labelledBy={gateId} onChange={(v) => updateRoute(i, { require_human_gate: v })} />
                  </span>
                  <IconButton icon="close" label={`Remove the ${conditionLabel(r().condition || 'new')} route`} onClick={() => removeAt('hands_off_to', i)} />
                  <span class="route-row__sent">
                    Sent as
                    <input
                      class="route-row__type"
                      aria-label="Handoff type"
                      spellcheck={false}
                      value={r().handoff_type}
                      onInput={(e) =>
                        c.setDraft('collaboration_topology', 'hands_off_to', i, 'handoff_type', e.currentTarget.value.toUpperCase().replace(/[^A-Z0-9_]/g, '_'))
                      }
                    />
                  </span>
                  <Show when={c.errors()[`route${i}`]}>
                    <span class="field__error" role="alert">
                      {c.errors()[`route${i}`]}
                    </span>
                  </Show>
                </div>
              );
            }}
          </Index>
        </section>

        <For each={candidates()}>
          {(cand) => {
            const key = insertionKey(cand.upstream.id, cand.routeIndex);
            const downstream = () => c.team().find((a) => a.role === cand.downstreamRole);
            const downName = () => downstream()?.name ?? humanize(cand.downstreamRole);
            const downRole = () => (downstream() ? shortRole(downstream()!) : humanize(cand.downstreamRole));
            return (
              <Checkbox
                class="insert-helper"
                checked={c.insertions().has(key)}
                onChange={(v) => c.setInsertion(key, v)}
                label={
                  <>
                    Put {c.who()} between {shortRole(cand.upstream)} and {downRole()}.{' '}
                    <span class="insert-helper__why">
                      {cand.upstream.name}’s “{conditionLabel(cand.route.condition)}” route moves from {downName()} to {c.who()}, so no work reaches{' '}
                      {downRole()} unreviewed.
                    </span>
                  </>
                }
              />
            );
          }}
        </For>
      </div>

      <aside class="hire-aside">
        <section class="col" style={{ gap: '8px' }} aria-labelledby="flow-h">
          <h3 id="flow-h" class="hire-h3">
            Route preview
          </h3>
          <div class="route-flow" role="img" aria-label={flowLabel()} data-rework={hasRework() ? 'true' : 'false'}>
            <div class="route-flow__row">
              <FlowNode name={leftNode().name} role={leftNode().role} tint={leftNode().tint} more={leftNode().more} />
              <span class="route-flow__arrow" aria-hidden="true">
                <Icon name="next" size={16} />
              </span>
              <FlowNode name={d.name || '?'} role={d.title || d.role_key || 'New hire'} tint={d.avatar_config.badge_color} current />
              <span class="route-flow__arrow" aria-hidden="true">
                <Icon name="next" size={16} />
              </span>
              <FlowNode name={rightNode().name} role={rightNode().role} tint={rightNode().tint} more={rightNode().more} />
            </div>
            <Show when={hasRework()}>
              <span class="route-flow__loop" aria-hidden="true" />
              <span class="route-flow__loop-head" aria-hidden="true" />
              <span class="route-flow__loop-label">rework, max {maxRework()} rounds</span>
            </Show>
          </div>
        </section>

        <Show
          when={!c.errors().routes}
          fallback={
            <Notice tone="error" role="alert">
              {c.errors().routes}
            </Notice>
          }
        >
          <Show
            when={report()}
            fallback={
              <Notice tone="neutral" role="status" busy={checking()}>
                {checkError()
                  ? `Could not check the routes: ${checkError()}`
                  : checking()
                    ? 'Checking the routes for loops…'
                    : 'The routes are checked for loops once this employee has a role key (step 1).'}
              </Notice>
            }
          >
            {(rep) => (
              <Show
                when={rep().valid}
                fallback={
                  <Notice tone="error" role="alert" title="This would loop forever.">
                    {rep().error?.message ?? `Loop: ${rep().cycle.join(' → ')}`}
                  </Notice>
                }
              >
                <Notice tone="success">
                  No unguarded loops. After {maxRework()} rejected rounds the task stops and comes to you.
                  {checking() ? ' Checking again…' : ''}
                </Notice>
              </Show>
            )}
          </Show>
          <Show when={unfilled().length}>
            <Notice tone="warning">
              Nobody holds {listJoin(unfilled())} yet. Work routed there waits in the queue until you hire one.
            </Notice>
          </Show>
        </Show>

        <Show when={previewAgent() && previewText()}>
          <section class="col" style={{ gap: '6px' }} aria-labelledby="roster-h">
            <h3 id="roster-h" class="hire-h3">
              What {previewAgent()!.name}’s next task will say
            </h3>
            <Show when={affected().length > 1}>
              <Segmented
                size="sm"
                label="Whose roster"
                options={affected().map((a) => ({ value: a.id, label: a.name }))}
                value={previewAgent()!.id}
                onChange={setPreviewFor}
              />
            </Show>
            {/* It scrolls when the roster is long: focusable, so the keyboard can scroll it too. */}
            <pre class="roster-pre" tabIndex={0} role="region" aria-labelledby="roster-h">
              {previewText()}
            </pre>
            <span class="hire-note">Layer 3 is rebuilt from these routes on every task start.</span>
          </section>
        </Show>
      </aside>
    </div>
  );
}

function FlowNode(props: { name: string; role: string; tint: string; current?: boolean; more?: number }) {
  return (
    <span class="route-node" data-current={props.current ? 'true' : undefined}>
      <AgentAvatar name={props.name} tint={props.tint} size={40} style={props.current ? { '--ring': 'var(--action)' } : undefined} />
      <span class="route-node__name">{props.name}</span>
      <span class="route-node__role">
        {props.role}
        {props.more ? ` +${props.more}` : ''}
      </span>
    </span>
  );
}
