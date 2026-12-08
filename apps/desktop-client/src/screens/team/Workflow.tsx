// Team workflow graph (plan P2.16, Workflow artboard): how work moves between desks, built from
// each employee's current routing rules. Handoffs are solid, rework runs dashed back to the
// sender, consults are dotted blue, your approval gates are violet; the Scrum Master watches from
// the lane underneath. Select a desk to trace its routes; "Edit routing" opens Hire step 3.

import { batch, createEffect, createMemo, createSignal, For, on, Show, untrack } from 'solid-js';
import { AgentAvatar } from '../../components/product/Agent';
import { hashHref, ROUTES, useOverlays } from '../../components/shell/nav';
import { WaitForOffice } from '../../components/shell/Wait';
import { Button, LinkButton } from '../../components/ui/Button';
import { EmptyState, Notice, Skeleton } from '../../components/ui/Feedback';
import { Popover } from '../../components/ui/Overlay';
import { listJoin } from '../../lib/format';
import type { AgentBlueprint, TopologyReport } from '../../protocol';
import { latestBlueprint } from '../../stores/catalog';
import { office, query } from '../../stores/office';
import { agentsInOrder, isScrumMaster, shortRole, visibleState } from '../../stores/selectors';
import { buildFlow, flowNotes, nodeSummary, ROLE_PHASE, type FlowEdge, type FlowModel } from './flow';
import { layoutFlow, pathOf, type FlowLayout } from './flowLayout';
import './workflow.css';

type Check =
  | { state: 'none' }
  | { state: 'checking' }
  | { state: 'valid' | 'invalid'; report: TopologyReport }
  | { state: 'unknown'; message: string };

export default function Workflow() {
  return (
    <WaitForOffice needProject>
      <WorkflowPage />
    </WaitForOffice>
  );
}

function WorkflowPage() {
  const overlays = useOverlays();
  const roster = createMemo(() => agentsInOrder(office));
  const people = createMemo(() => roster().filter((a) => !isScrumMaster(a)));

  // Lay the graph out again only when routing could have changed: who works here, their
  // revisions, names and bench state, the Kickoff gates, and the phases of custom roles.
  const shape = createMemo(() => {
    const p = office.project;
    const g = office.settings?.gates;
    const parts = [p?.id ?? '', p?.name ?? '', g ? `${+g.after_requirements}${+g.after_blueprint}${+g.before_delivery}` : '-'];
    for (const a of roster()) {
      const benched = a.state === 'FROZEN' && a.frozen_reason === 'BENCHED';
      parts.push(`${a.id}@${a.current_rev}:${a.role}:${a.name}:${a.title}:${benched ? 'b' : ''}`);
    }
    const custom = new Set<string>();
    for (const t of Object.values(office.tasks)) if (t.kind === 'WORK' && !ROLE_PHASE[t.assigned_role]) custom.add(`${t.assigned_role}:${t.phase}`);
    parts.push([...custom].sort().join(','));
    return parts.join('|');
  });

  const [graph, setGraph] = createSignal<{ model: FlowModel; layout: FlowLayout } | null>(null);
  const [phase, setPhase] = createSignal<'loading' | 'ready' | 'error'>('loading');
  const [error, setError] = createSignal<string | null>(null);
  const [check, setCheck] = createSignal<Check>({ state: 'none' });
  const [selected, setSelected] = createSignal<string | null>(null);
  const [menu, setMenu] = createSignal<HTMLElement | null>(null);

  let seq = 0;
  async function build() {
    const run = ++seq;
    const agents = untrack(() => roster().map((a) => ({ ...a })));
    if (!agents.some((a) => !isScrumMaster(a))) {
      batch(() => {
        setGraph(null);
        setPhase('ready');
        setCheck({ state: 'none' });
      });
      return;
    }
    if (!untrack(graph)) setPhase('loading');
    try {
      const entries = await Promise.all(agents.map(async (a) => [a.id, (await latestBlueprint(a.id)).blueprint] as const));
      if (run !== seq) return;
      const model = buildFlow({
        agents,
        blueprints: Object.fromEntries(entries),
        projectName: office.project?.name ?? 'Your project',
        gates: office.settings?.gates ?? null,
        tasks: Object.values(office.tasks),
      });
      const layout = await layoutFlow(model);
      if (run !== seq) return;
      batch(() => {
        setGraph({ model, layout });
        setPhase('ready');
        setError(null);
        if (selected() && !model.nodes.some((n) => n.id === selected())) setSelected(null);
      });
      void validate(entries, run);
    } catch (e) {
      if (run !== seq) return;
      batch(() => {
        setError(e instanceof Error ? e.message : String(e));
        setPhase('error');
      });
    }
  }

  // The engine's own loop check (TC-DAG-04), with one current blueprint standing in for its desk.
  async function validate(entries: readonly (readonly [string, AgentBlueprint])[], run: number) {
    const pid = office.project?.id;
    const person = entries.find(([id]) => {
      const a = office.agents[id];
      return a && !isScrumMaster(a);
    });
    if (!pid || !person) return setCheck({ state: 'none' });
    if (check().state === 'none' || check().state === 'unknown') setCheck({ state: 'checking' });
    try {
      const r = await query({ type: 'ValidateTopology', project_id: pid, blueprint: person[1], agent_id: person[0] }, 'Topology');
      if (run !== seq) return;
      setCheck({ state: r.report.valid ? 'valid' : 'invalid', report: r.report });
    } catch (e) {
      if (run !== seq) return;
      setCheck({ state: 'unknown', message: e instanceof Error ? e.message : String(e) });
    }
  }

  createEffect(on(shape, () => void build()));

  const editRouting = (agentId: string) => {
    setMenu(null);
    overlays.openDialog('hire', { edit: agentId, step: '3' });
  };

  const model = () => graph()?.model ?? null;
  const layout = () => graph()?.layout ?? null;
  const notes = createMemo(() => {
    const m = model();
    return m ? flowNotes(m, office.settings?.max_rework_cycles ?? 3) : [];
  });
  const gateCount = createMemo(() => model()?.nodes.filter((n) => n.kind === 'gate').length ?? 0);
  const selectedAgent = createMemo(() => (selected() ? (office.agents[selected()!] ?? null) : null));

  // A selected desk keeps its own routes and neighbours bright.
  const touches = (e: FlowEdge, id: string) => e.from === id || e.to === id;
  const edgeDim = (e: FlowEdge) => {
    const id = selected();
    return !!id && !touches(e, id);
  };
  const nodeDim = (nodeId: string) => {
    const id = selected();
    const m = model();
    if (!id || !m || id === nodeId) return false;
    return !m.edges.some((e) => touches(e, id) && touches(e, nodeId));
  };

  const cycleOwner = createMemo(() => {
    const c = check();
    if (c.state !== 'invalid') return null;
    const role = c.report.cycle[0];
    return people().find((a) => a.role === role) ?? null;
  });

  return (
    <div class="page" style={{ gap: '14px' }}>
      <div class="page__head" style={{ 'align-items': 'flex-end' }}>
        <div class="col" style={{ gap: '10px' }}>
          <div role="group" aria-label="Team views" class="view-toggle" style={{ 'align-self': 'flex-start' }}>
            <a href={hashHref(ROUTES.team)}>Roster</a>
            <a href={hashHref(ROUTES.workflow)} aria-current="page">
              Workflow
            </a>
          </div>
          <div>
            <h1 class="page__title">How work moves between desks</h1>
            <p class="page__sub">Built from each employee’s routing rules. Hire or rewire anyone and every prompt’s colleague list updates itself.</p>
          </div>
        </div>
        <div class="page__actions">
          <Show when={check().state !== 'none'}>
            <span class="flow-valid" data-state={check().state} role="status" title={check().state === 'invalid' ? (check() as { report: TopologyReport }).report.error?.message : undefined}>
              <Show when={check().state === 'valid'}>
                <svg width="14" height="14" viewBox="0 0 16 16" aria-hidden="true">
                  <path d="M3.5 8.4 6.4 11.2 12.5 5" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" />
                </svg>
              </Show>
              {check().state === 'valid'
                ? 'Valid · every loop has an exit'
                : check().state === 'invalid'
                  ? 'Loop without an exit'
                  : check().state === 'checking'
                    ? 'Checking routes…'
                    : 'Routes not checked'}
            </span>
          </Show>
          <Button
            variant="primary"
            aria-haspopup={selectedAgent() ? undefined : 'dialog'}
            disabled={!people().length}
            onClick={(e) => {
              const a = selectedAgent();
              if (a && !isScrumMaster(a)) editRouting(a.id);
              else setMenu(menu() ? null : e.currentTarget);
            }}
          >
            {selectedAgent() && !isScrumMaster(selectedAgent()!) ? `Edit ${selectedAgent()!.name}’s routing` : 'Edit routing'}
          </Button>
        </div>
      </div>

      <Show when={menu()}>
        {(anchor) => (
          <Popover anchor={anchor()} onClose={() => setMenu(null)} label="Whose routing?" width={300} placement="bottom-end">
            <span class="menu-label">Whose routing?</span>
            <For each={people()}>
              {(a) => (
                <button type="button" class="menu-item" style={{ height: 'auto', padding: '7px 10px', gap: '10px' }} onClick={() => editRouting(a.id)}>
                  <AgentAvatar name={a.name} tint={a.avatar_tint} state={visibleState(a)} size={26} />
                  <span style={{ 'font-weight': 600 }}>{a.name}</span>
                  <span class="menu-item__meta">{shortRole(a)}</span>
                </button>
              )}
            </For>
          </Popover>
        )}
      </Show>

      <Show when={check().state === 'invalid'}>
        <Notice
          tone="error"
          role="alert"
          title="A loop has no way out"
          action={
            <Show when={cycleOwner()}>
              {(a) => (
                <Button size="sm" onClick={() => editRouting(a().id)}>
                  Edit {a().name}’s routing
                </Button>
              )}
            </Show>
          }
        >
          {(check() as { report: TopologyReport }).report.error?.message ?? 'Some routes can never leave their cycle.'}
        </Notice>
      </Show>
      <Show when={check().state === 'unknown'}>
        <Notice tone="warning" title="The routes could not be checked" action={<LinkButton onClick={() => void build()}>Check again</LinkButton>}>
          {(check() as { message: string }).message}
        </Notice>
      </Show>

      <div role="group" aria-label="Legend" class="flow-legend">
        <span>
          <svg width="28" height="8" viewBox="0 0 28 8" aria-hidden="true">
            <path d="M1 4H22" stroke="var(--ink-secondary)" stroke-width="2" stroke-linecap="round" />
            <path d="M21 1 26 4 21 7Z" fill="var(--ink-secondary)" />
          </svg>
          Handoff
        </span>
        <span>
          <svg width="28" height="8" viewBox="0 0 28 8" aria-hidden="true">
            <path d="M1 4H22" stroke="var(--border-control)" stroke-width="2" stroke-dasharray="6 4" stroke-linecap="round" />
            <path d="M21 1 26 4 21 7Z" fill="var(--border-control)" />
          </svg>
          Rework to the sender
        </span>
        <span>
          <svg width="28" height="8" viewBox="0 0 28 8" aria-hidden="true">
            <path d="M2 4H26" stroke="var(--action)" stroke-width="2.5" stroke-dasharray="0.1 6" stroke-linecap="round" />
          </svg>
          Consult, no handoff
        </span>
        <span>
          <svg width="14" height="14" viewBox="0 0 14 14" aria-hidden="true">
            <path d="M7 1 13 7 7 13 1 7z" fill="var(--decision)" />
          </svg>
          Needs your approval
        </span>
      </div>

      <Show when={selected() && model()}>
        <div class="flow-focus" role="status">
          <span class="flow-focus__text">
            <strong>{selectedAgent()?.name}</strong> · {nodeSummary(model()!, selected()!)}
          </span>
          <span class="row" style={{ gap: '6px' }}>
            <Button size="sm" onClick={() => overlays.inspect(selected()!)}>
              Open desk
            </Button>
            <Button size="sm" variant="ghost" onClick={() => setSelected(null)}>
              Clear
            </Button>
          </span>
        </div>
      </Show>

      <Show
        when={people().length}
        fallback={
          <EmptyState
            icon="hire"
            title="No routes yet"
            action={
              <Button variant="primary" icon="hire" onClick={() => overlays.openDialog('hire', { step: '1' })}>
                Hire agent
              </Button>
            }
          >
            Hire your first employee and their routing rules draw the graph here.
          </EmptyState>
        }
      >
        <Show when={phase() !== 'error'} fallback={<Notice tone="error" title="The graph could not be drawn" action={<LinkButton onClick={() => void build()}>Try again</LinkButton>}>{error()}</Notice>}>
          <Show
            when={layout()}
            fallback={
              <div aria-busy="true" aria-label="Drawing the workflow graph">
                <Skeleton height="360px" style={{ 'border-radius': 'var(--radius-xl)' }} />
              </div>
            }
          >
            {(l) => (
              <Show
                when={l().nodes.length}
                fallback={
                  <EmptyState icon="workflow" title="Nobody has a route yet">
                    Edit someone’s routing to send work between desks.
                  </EmptyState>
                }
              >
                <div
                  class="flow-scroll"
                  role="region"
                  aria-label="Workflow graph"
                  tabIndex={0}
                  onKeyDown={(e) => {
                    if (e.key === 'Escape' && selected()) {
                      e.stopPropagation();
                      setSelected(null);
                    }
                  }}
                >
                  <div class="flow-canvas" style={{ width: `${l().width}px`, height: `${l().height}px` }}>
                    <Show when={l().lane}>{(lane) => <div class="flow-lane" aria-hidden="true" style={boxStyle(lane())} />}</Show>
                    <svg class="flow-svg" width={l().width} height={l().height} role="group" aria-label="Routes between desks">
                      <defs>
                        <marker id="flow-arrow-handoff" orient="auto" markerWidth="5" markerHeight="5" refX="2" refY="2" overflow="visible">
                          <path d="M0 0 L4 2 L0 4 Z" fill="var(--ink-secondary)" />
                        </marker>
                        <marker id="flow-arrow-rework" orient="auto" markerWidth="5" markerHeight="5" refX="2" refY="2" overflow="visible">
                          <path d="M0 0 L4 2 L0 4 Z" fill="var(--border-control)" />
                        </marker>
                      </defs>
                      <For each={l().edges}>
                        {(e) => {
                          const d = pathOf(e.points, e.edge.kind === 'handoff' ? 0 : 4);
                          return (
                            <g class={`flow-edge flow-edge--${e.edge.kind}`} role="img" aria-label={e.edge.label} data-dim={edgeDim(e.edge) ? 'true' : undefined}>
                              <title>{e.edge.label}</title>
                              <path class="flow-edge__hit" d={d} />
                              <path class="flow-edge__line" d={d} marker-end={e.edge.kind === 'consult' ? undefined : `url(#flow-arrow-${e.edge.kind})`} />
                            </g>
                          );
                        }}
                      </For>
                    </svg>
                    <For each={l().edges.filter((e) => e.caption)}>
                      {(e) => (
                        <div
                          class={`flow-caption flow-caption--${e.edge.kind}`}
                          aria-hidden="true"
                          data-dim={edgeDim(e.edge) ? 'true' : undefined}
                          style={{ ...boxStyle(e.caption!.box), 'text-align': e.caption!.align }}
                        >
                          {e.caption!.text}
                        </div>
                      )}
                    </For>
                    <For each={l().nodes}>
                      {(p) => {
                        const n = p.node;
                        if (n.kind === 'agent') {
                          return (
                            <button
                              type="button"
                              class="flow-node flow-node--agent"
                              style={boxStyle(p.box)}
                              aria-pressed={selected() === n.id}
                              data-benched={n.benched ? 'true' : undefined}
                              data-dim={nodeDim(n.id) ? 'true' : undefined}
                              onClick={() => setSelected(selected() === n.id ? null : n.id)}
                            >
                              <span>
                                <b>{n.title}</b>
                                <br />
                                <span class="flow-node__sub">
                                  {n.sub}
                                  {n.benched ? ' · benched' : ''}
                                </span>
                              </span>
                              {/* After the node's own text (WCAG 2.5.3): the full title and its routes. */}
                              <span class="visually-hidden">{`, ${n.agent?.title ?? n.sub}. ${nodeSummary(model()!, n.id)}`}</span>
                            </button>
                          );
                        }
                        if (n.kind === 'gate') {
                          return (
                            <>
                              <div
                                class="flow-node flow-node--gate"
                                role="img"
                                aria-label={`Your approval: ${n.sub.toLowerCase()}`}
                                title={n.sub}
                                style={boxStyle(p.box)}
                                data-dim={nodeDim(n.id) ? 'true' : undefined}
                              >
                                <span>
                                  Your
                                  <br />
                                  approval
                                </span>
                              </div>
                              <Show when={gateCount() > 1}>
                                <div class="flow-gate-caption" aria-hidden="true" style={{ left: `${p.box.x - 12}px`, top: `${p.box.y + p.box.h + 4}px`, width: `${p.box.w + 24}px` }}>
                                  {n.sub}
                                </div>
                              </Show>
                            </>
                          );
                        }
                        return (
                          <div class={`flow-node flow-node--${n.kind}`} style={boxStyle(p.box)} data-dim={nodeDim(n.id) ? 'true' : undefined}>
                            <span>
                              <b>{n.title}</b>
                              <br />
                              {n.sub}
                            </span>
                          </div>
                        );
                      }}
                    </For>
                    <Show when={l().lane}>
                      {(lane) => (
                        <p class="flow-lane__text" style={{ left: `${lane().x + 16}px`, top: `${lane().y + 12}px`, 'max-width': `${lane().w - 32}px` }}>
                          <b>{listJoin(model()!.scrum.map((a) => a.name))} · Scrum Master</b> watches every handoff, rework and alert from the stand-up wall, and
                          never writes product code.
                        </p>
                      )}
                    </Show>
                  </div>
                </div>
              </Show>
            )}
          </Show>
        </Show>
      </Show>

      <Show when={notes().length}>
        <div class="flow-notes">
          <For each={notes()}>
            {(note) => (
              <p class="flow-note">
                <strong>{note.lead}</strong> {note.text}
              </p>
            )}
          </For>
        </div>
      </Show>
    </div>
  );
}

function boxStyle(b: { x: number; y: number; w: number; h: number }) {
  return { left: `${b.x}px`, top: `${b.y}px`, width: `${b.w}px`, height: `${b.h}px` };
}
