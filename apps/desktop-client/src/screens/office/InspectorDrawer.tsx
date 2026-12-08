import { createMemo, createResource, createSignal, For, Match, Show, Switch } from 'solid-js';
import { useOverlays } from '../../components/shell/nav';
import { AgentAvatar, StatusPill } from '../../components/product/Agent';
import { AgentPicker } from '../../components/product/AgentPicker';
import { CodeView } from '../../components/product/CodeView';
import { isStreaming } from '../../components/product/LiveStream';
import { Button } from '../../components/ui/Button';
import { EmptyState, Skeleton } from '../../components/ui/Feedback';
import { UnderlineTabs } from '../../components/ui/Nav';
import { ConfirmDialog, Dialog, Drawer } from '../../components/ui/Overlay';
import { Icon } from '../../design/Icon';
import { clock, elapsed, humanize, money } from '../../lib/format';
import type { Agent, AgentRevision, CompiledPrompt, Criterion } from '../../protocol';
import { now, office, query, request } from '../../stores/office';
import { agentName, engineDetail, isScrumMaster, shortRole, stateLabel, visibleState } from '../../stores/selectors';
import { createAgentStream, viewText } from '../../stores/streams';
import { toast, toastError } from '../../stores/ui';
import { historyActor, historyLabel } from './history';
import { modelLabel } from './SidePanel';
import './drawers.css';

type Tab = 'live' | 'reason' | 'prompt' | 'history';

/** The desk inspector drawer (Desk-Inspector artboard, plan P2.9). */
export default function InspectorDrawer(props: { agentId: string }) {
  const overlays = useOverlays();
  const agent = () => office.agents[props.agentId];
  return (
    <Show
      when={agent()}
      fallback={
        <Drawer label="Desk inspector" onClose={overlays.closePanel} head={<strong>Desk inspector</strong>}>
          <EmptyState icon="inspect" title="This agent has left the office">
            They were dismissed, or the project changed.
          </EmptyState>
        </Drawer>
      }
    >
      {(a) => <Inspector agent={a()} />}
    </Show>
  );
}

function Inspector(props: { agent: Agent }) {
  const overlays = useOverlays();
  const a = () => props.agent;
  const vs = () => visibleState(a());
  const task = () => (a().current_task_id ? office.tasks[a().current_task_id!] : undefined);
  const turn = () => office.turns[a().id];
  const [tab, setTab] = createSignal<Tab>((overlays.params.tab as Tab) ?? 'live');
  const [busy, setBusy] = createSignal<string | null>(null);
  const [picking, setPicking] = createSignal<HTMLElement | null>(null);
  const [confirmUndo, setConfirmUndo] = createSignal(false);
  const benched = () => a().state === 'FROZEN' && a().frozen_reason === 'BENCHED';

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

  const criteria = () => task()?.acceptance_criteria ?? [];
  const met = () => criteria().filter((c) => c.status === 'DONE').length;

  return (
    <>
      <Drawer
        label={`Desk inspector: ${a().name}`}
        onClose={overlays.closePanel}
        bodyStyle={{ gap: '16px' }}
        head={
          <div class="dhead">
            <div class="dhead__row">
              <AgentAvatar name={a().name} tint={a().avatar_tint} state={vs()} size={46} halo />
              <div class="grow" style={{ 'min-width': 0 }}>
                <h2 class="dhead__name">{a().name}</h2>
                <p class="dhead__sub">
                  {a().title} · <span class="num-mono" style={{ 'font-size': '11.5px' }}>{a().role}</span>
                </p>
              </div>
              <StatusPill state={vs()} label={`${stateLabel(vs())} · ${engineDetail(a())}`} />
              <button type="button" class="btn btn--plain btn--icon" aria-label="Close desk inspector" onClick={overlays.closePanel}>
                <Icon name="close" size={20} />
              </button>
            </div>
            <div class="dchips">
              <span class="dchip">
                <Icon name="model" size={16} />
                <strong>{modelLabel(a().primary_model)}</strong>
              </span>
              <Show when={a().fallback_model}>
                <span class="dchip">Fallback · {modelLabel(a().fallback_model)}</span>
              </Show>
              <Show when={task()}>
                <span class="dchip">
                  Task <span class="num-mono">{money(task()!.spent_usd)}</span>
                </span>
                <span class="dchip">
                  Elapsed <span class="num-mono">{elapsed(now() - (task()!.started_at ?? task()!.updated_at))}</span>
                </span>
              </Show>
              <Show when={task()?.git_branch}>
                <span class="dchip num-mono" style={{ 'font-size': '11.5px' }}>
                  <Icon name="branch" size={16} />
                  {task()!.git_branch}
                </span>
              </Show>
            </div>
          </div>
        }
        footer={
          <>
            <Show when={!isScrumMaster(a())}>
              <Button variant="decision" icon="tap" onClick={() => overlays.tap(a().id)}>
                Tap shoulder · pause &amp; chat
              </Button>
              <Button
                variant="secondary"
                disabled={!task()}
                aria-haspopup="dialog"
                onClick={(e) => setPicking(e.currentTarget)}
                title={task() ? undefined : 'Nothing to reassign right now'}
              >
                Reassign
              </Button>
              <Show
                when={benched()}
                fallback={
                  <Button
                    variant="secondary"
                    busy={busy() === 'bench'}
                    disabled={a().is_fixed}
                    onClick={() => run('bench', () => request({ type: 'FireOrFreezeAgent', agent_id: a().id, action: 'FREEZE' }), `${a().name} is benched and keeps the desk.`)}
                  >
                    Bench
                  </Button>
                }
              >
                <Button
                  variant="secondary"
                  busy={busy() === 'resume'}
                  onClick={() => run('resume', () => request({ type: 'FireOrFreezeAgent', agent_id: a().id, action: 'RESUME' }), `${a().name} is back at work.`)}
                >
                  Bring back
                </Button>
              </Show>
            </Show>
            <span class="spacer" style={{ flex: '1 1 auto' }} />
            <Show when={turn()?.snapshot_tree && !isScrumMaster(a())}>
              <Button variant="ghost" onClick={() => setConfirmUndo(true)}>
                Undo last turn
              </Button>
            </Show>
          </>
        }
      >
        <Show when={task()}>
          {(t) => (
            <section class="objective" aria-labelledby="obj-h">
              <div class="row row--between" style={{ 'align-items': 'baseline' }}>
                <h3 id="obj-h" class="overline" style={{ margin: 0 }}>
                  Current objective
                </h3>
                <Show when={criteria().length}>
                  <span style={{ 'font-size': '12px', color: 'var(--ink-secondary)' }}>
                    {met()} of {criteria().length} criteria met
                  </span>
                </Show>
              </div>
              <p style={{ margin: 0, 'font-size': '14px', 'font-weight': 600 }}>
                <span class="num-mono" style={{ 'font-size': '12.5px', 'font-weight': 500, color: 'var(--ink-muted)' }}>
                  {t().key}
                </span>{' '}
                {t().title}
              </p>
              <Show when={criteria().length}>
                <ul>
                  <For each={criteria()}>{(c) => <CriterionItem c={c} />}</For>
                </ul>
              </Show>
            </section>
          )}
        </Show>

        <UnderlineTabs
          label="Inspector views"
          idPrefix="insp"
          value={tab()}
          onChange={setTab}
          options={[
            { value: 'live', label: 'Live work' },
            { value: 'reason', label: 'Reasoning' },
            { value: 'prompt', label: 'Prompt & config' },
            { value: 'history', label: 'History' },
          ]}
        />

        <div role="tabpanel" id={`insp-panel-${tab()}`} aria-labelledby={`insp-tab-${tab()}`} class="col" style={{ gap: '12px' }}>
          <Switch>
            <Match when={tab() === 'live'}>
              <LiveWork agent={a()} />
            </Match>
            <Match when={tab() === 'reason'}>
              <Reasoning agent={a()} />
            </Match>
            <Match when={tab() === 'prompt'}>
              <PromptConfig agent={a()} />
            </Match>
            <Match when={tab() === 'history'}>
              <History agent={a()} />
            </Match>
          </Switch>
        </div>
      </Drawer>

      <Show when={picking()}>
        {(anchor) => (
          <AgentPicker
            anchor={anchor()}
            label={`Reassign ${task()?.key ?? 'the task'} to`}
            exclude={[a().id]}
            role={task()?.assigned_role}
            onClose={() => setPicking(null)}
            onPick={(to) => {
              setPicking(null);
              const t = task();
              if (!t) return;
              void run('reassign', () => request({ type: 'ReassignTask', task_id: t.id, agent_id: to.id }), `${t.key} moved to ${to.name}.`);
            }}
          />
        )}
      </Show>

      <Show when={confirmUndo()}>
        <ConfirmDialog
          title={`Undo ${a().name}’s last turn?`}
          body={
            <>
              Files go back to snapshot <span class="num-mono">{(turn()?.snapshot_tree ?? '').slice(0, 7)}</span>, taken before the turn. The turn’s cost stays on the
              ledger.
            </>
          }
          confirmLabel="Undo the turn"
          tone="danger"
          busy={busy() === 'undo'}
          onCancel={() => setConfirmUndo(false)}
          onConfirm={() =>
            void run(
              'undo',
              async () => {
                await request({ type: 'UndoLastTurn', agent_id: a().id });
                setConfirmUndo(false);
              },
              'The last turn was undone.',
            )
          }
        />
      </Show>
    </>
  );
}

function CriterionItem(props: { c: Criterion }) {
  return (
    <li data-status={props.c.status}>
      <span class="crit-glyph" data-status={props.c.status} aria-hidden="true">
        <Show when={props.c.status === 'DONE'}>
          <svg width="10" height="10" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
            <path d="M2.5 6.2 4.8 8.5 9.5 3.6" />
          </svg>
        </Show>
      </span>
      <span>
        {props.c.text}
        <span class="visually-hidden">{props.c.status === 'DONE' ? ' (met)' : props.c.status === 'DOING' ? ' (in progress)' : ' (to do)'}</span>
      </span>
    </li>
  );
}

function LiveWork(props: { agent: Agent }) {
  const stream = createAgentStream(() => props.agent.id);
  const [chosen, setChosen] = createSignal<string | null>(null);
  const files = createMemo(() => {
    stream.version();
    return [...stream.mirror.files.keys()];
  });
  const activePath = () => {
    const c = chosen();
    if (c && files().includes(c)) return c;
    stream.version();
    return stream.mirror.activeFile()?.path ?? null;
  };
  const viewOf = () => {
    stream.version();
    const p = activePath();
    return p ? (stream.mirror.files.get(p) ?? null) : null;
  };
  const streaming = () => isStreaming(stream.info().lastChunkAt, now());
  const turn = () => office.turns[props.agent.id];
  const reads = createMemo(() => {
    const t = turn();
    if (!t) return [];
    const seen = new Set<string>();
    return office.docReads
      .filter((r) => r.agentId === props.agent.id && r.at >= t.started_at)
      .filter((r) => (seen.has(r.docId) ? false : (seen.add(r.docId), true)));
  });
  const consult = createMemo(() => {
    const list = Object.values(office.consults).filter((c) => c.from_agent_id === props.agent.id);
    return list.sort((x, y) => y.asked_at - x.asked_at)[0];
  });

  return (
    <>
      <section aria-label="Live work" class="col" style={{ gap: '12px' }}>
        <div class="live-box">
          <Show when={files().length > 0}>
            <div class="file-tabs" role="tablist" aria-label="Files being written">
              <For each={files()}>
                {(p) => (
                  <button type="button" role="tab" class="file-tab" aria-selected={p === activePath() ? 'true' : 'false'} title={p} onClick={() => setChosen(p)}>
                    {p.split('/').pop()}
                    <Show when={p === stream.info().activePath && streaming()}>
                      <i aria-hidden="true" />
                    </Show>
                  </button>
                )}
              </For>
            </div>
          </Show>
          <Show
            when={viewOf()}
            fallback={
              <div style={{ padding: '24px 16px', color: 'var(--ink-muted)', 'font-size': '13px', 'text-align': 'center' }}>
                {visibleState(props.agent) === 'working' ? 'Waiting for the first lines of code…' : `${props.agent.name} is not writing code right now.`}
              </div>
            }
          >
            <CodeView
              stream={viewOf()}
              path={activePath()}
              added
              follow
              wrap={false}
              caret={streaming()}
              maxHeight="360px"
              label={`Streaming edit to ${activePath() ?? 'a file'}`}
            />
          </Show>
          <div class="live-status">
            <span class="row" style={{ gap: '6px' }}>
              <span class="live-dot" data-idle={streaming() ? 'false' : 'true'} aria-hidden="true" />
              {streaming() ? (
                <>
                  Streaming · <span class="num-mono">{stream.info().tokensPerSecond} tok/s</span>
                </>
              ) : (
                'Quiet'
              )}
            </span>
            <Show when={turn()?.snapshot_tree}>
              <span class="row" style={{ gap: '6px' }}>
                Snapshot <span class="num-mono" style={{ color: 'var(--ink)' }}>{turn()!.snapshot_tree!.slice(0, 7)}</span> taken before this turn
              </span>
            </Show>
          </div>
        </div>
      </section>

      <Show when={(turn()?.files.length ?? 0) > 0 || reads().length > 0}>
        <section aria-labelledby="files-h" class="col" style={{ gap: '6px' }}>
          <h3 id="files-h" class="overline" style={{ margin: 0 }}>
            Files in this turn
          </h3>
          <div class="rows">
            <For each={turn()?.files ?? []}>
              {(f) => (
                <div>
                  <span class="num-mono ellipsis" style={{ 'font-size': '12px' }} title={f.path}>
                    {f.path}
                  </span>
                  <span class="num-mono" style={{ 'font-size': '11.5px' }}>
                    <span style={{ color: 'var(--idle-ink)' }}>+{f.added}</span> <span style={{ color: 'var(--error-ink)' }}>−{f.removed}</span>
                  </span>
                  <Show
                    when={f.lease}
                    fallback={
                      <span class="badge" data-tone={f.action === 'CREATED' ? 'action' : f.action === 'DELETED' ? 'error' : undefined}>
                        {f.action === 'CREATED' ? 'New file' : f.action === 'DELETED' ? 'Deleted' : 'Edited'}
                      </span>
                    }
                  >
                    <span class="badge" data-tone="working">
                      Write lease
                    </span>
                  </Show>
                </div>
              )}
            </For>
            <For each={reads()}>
              {(r) => {
                const doc = () => office.docs[r.docId];
                return (
                  <div>
                    <span class="num-mono ellipsis" style={{ 'font-size': '12px' }}>
                      {doc()?.path ?? r.docId}
                    </span>
                    <span class="num-mono" style={{ 'font-size': '11.5px', color: 'var(--ink-muted)' }}>
                      read
                    </span>
                    <span class="badge">Wiki{doc()?.pinned ? ' · pinned' : ''}</span>
                  </div>
                );
              }}
            </For>
          </div>
        </section>
      </Show>

      <Show when={consult()}>
        {(c) => (
          <section aria-label="Last consult" class="consult-note">
            <Icon name="ask" size={16} />
            <p>
              <strong>Consulted {agentName(office, c().to_agent_id)}</strong> at {clock(c().asked_at)} · “{c().question}”
              {c().answer ? (
                <>
                  {' '}
                  → “{c().answer}” Answered in {Math.max(1, Math.round(((c().answered_at ?? c().asked_at) - c().asked_at) / 1000))} s without pausing{' '}
                  {agentName(office, c().to_agent_id)}’s task.
                </>
              ) : (
                ' Waiting for the answer.'
              )}
            </p>
          </section>
        )}
      </Show>
    </>
  );
}

function Reasoning(props: { agent: Agent }) {
  const stream = createAgentStream(() => props.agent.id);
  const task = () => (props.agent.current_task_id ? office.tasks[props.agent.current_task_id] : undefined);
  const steps = () => task()?.progress?.steps ?? [];
  const current = () => task()?.progress?.current ?? 0;
  const log = createMemo(() => {
    stream.version();
    return viewText(stream.mirror.thought);
  });
  let pre: HTMLPreElement | undefined;
  return (
    <section aria-label="Reasoning trace" class="col" style={{ gap: '10px' }}>
      <Show when={steps().length}>
        <ol class="trace">
          <For each={steps()}>
            {(s, i) => {
              const status = () => (i() < current() ? 'done' : i() === current() ? 'current' : 'todo');
              return (
                <li data-status={status()}>
                  <span class="trace__n">{i() + 1}</span>
                  <span>
                    <strong>
                      {status() === 'current' ? 'Now: ' : status() === 'todo' ? 'Next: ' : ''}
                      {s}
                    </strong>
                  </span>
                </li>
              );
            }}
          </For>
        </ol>
      </Show>
      <Show when={task()?.progress?.thought}>
        <p class="quote">“{task()!.progress!.thought}”</p>
      </Show>
      <Show
        when={log()}
        fallback={<p style={{ margin: 0, color: 'var(--ink-muted)', 'font-size': '13px' }}>No reasoning streamed in this session yet.</p>}
      >
        <pre
          class="thought-log"
          ref={(el) => {
            pre = el;
            queueMicrotask(() => pre && (pre.scrollTop = pre.scrollHeight));
          }}
          aria-label="Reasoning, live"
        >
          {log()}
        </pre>
      </Show>
    </section>
  );
}

function PromptConfig(props: { agent: Agent }) {
  const overlays = useOverlays();
  const [revisions, { refetch }] = createResource(
    () => `${props.agent.id}:${props.agent.current_rev}`,
    async () => (await query({ type: 'GetRevisions', agent_id: props.agent.id }, 'Revisions')).revisions,
  );
  const current = createMemo<AgentRevision | undefined>(() => revisions()?.find((r) => r.rev === props.agent.current_rev) ?? revisions()?.[0]);
  const [busy, setBusy] = createSignal<number | null>(null);
  const [compiled, setCompiled] = createSignal<CompiledPrompt | null>(null);
  const [loadingCompiled, setLoadingCompiled] = createSignal(false);

  const rollback = async (rev: number) => {
    setBusy(rev);
    try {
      await request({ type: 'RollbackAgentRevision', agent_id: props.agent.id, rev });
      toast(`${props.agent.name} is back on v${rev}. The next turn uses it.`);
      void refetch();
    } catch (e) {
      toastError(e, 'Could not roll back');
    } finally {
      setBusy(null);
    }
  };
  const preview = async () => {
    setLoadingCompiled(true);
    try {
      const r = await query({ type: 'GetCompiledPrompt', agent_id: props.agent.id, task_id: props.agent.current_task_id }, 'CompiledPrompt');
      setCompiled(r.prompt);
    } catch (e) {
      toastError(e, 'Could not compile the prompt');
    } finally {
      setLoadingCompiled(false);
    }
  };
  const roles = (list: string[]) =>
    list.length
      ? list
          .map((r) => {
            const who = Object.values(office.agents).find((x) => x.role === r && !x.dismissed_at);
            return who ? `${who.name} (${shortRole(who)})` : r === '$PREVIOUS_SENDER' ? 'whoever sent it' : r === 'DONE' ? 'done' : humanize(r);
          })
          .join(', ')
      : 'nobody';

  return (
    <section aria-label="Prompt and config" class="col" style={{ gap: '12px' }}>
      <Show when={!revisions.loading || revisions()} fallback={<Skeleton height="120px" />}>
        <Show when={current()} fallback={<p style={{ margin: 0, color: 'var(--ink-muted)' }}>No revisions recorded.</p>}>
          {(r) => (
            <>
              <div class="row row--between">
                <span class="row" style={{ gap: '6px', 'font-size': '12.5px', color: 'var(--ink-secondary)' }}>
                  System prompt <span class="badge" data-tone="action">v{r().rev} · current</span>
                </span>
                <span class="row" style={{ gap: '12px' }}>
                  <button type="button" class="link" onClick={preview} aria-busy={loadingCompiled()}>
                    Preview compiled
                  </button>
                  <button type="button" class="link" onClick={() => overlays.openDialog('hire', { step: '2', edit: props.agent.id })}>
                    Edit prompt
                  </button>
                </span>
              </div>
              <div class="prompt-card">
                <div>
                  <strong>Mission &amp; persona</strong>
                  {r().blueprint.user_authored_prompt.mission_and_persona || '—'}
                </div>
                <div>
                  <strong>Duties</strong>
                  {r().blueprint.user_authored_prompt.step_by_step_duties || '—'}
                </div>
                <div>
                  <strong>Rules</strong>
                  {r().blueprint.user_authored_prompt.constraints_and_rules || '—'}
                </div>
              </div>
              <h3 class="overline" style={{ margin: 0 }}>
                Version history
              </h3>
              <div class="rows versions">
                <For each={[...(revisions() ?? [])].sort((x, y) => y.rev - x.rev)}>
                  {(v) => (
                    <div>
                      <span class="num-mono" style={{ 'font-weight': 500, width: '28px' }}>
                        v{v.rev}
                      </span>
                      <span class="grow" style={{ color: 'var(--ink-secondary)' }}>
                        {v.note || (v.source === 'TEMPLATE' ? `Starter template ${v.blueprint.role_key}` : 'No note')}
                      </span>
                      <Show
                        when={v.rev !== props.agent.current_rev}
                        fallback={<span style={{ color: 'var(--ink-muted)' }}>Current</span>}
                      >
                        <Button size="xs" variant="secondary" busy={busy() === v.rev} disabled={busy() !== null} onClick={() => rollback(v.rev)}>
                          Roll back to v{v.rev}
                        </Button>
                      </Show>
                    </div>
                  )}
                </For>
              </div>
              <div class="dchips">
                <span class="dchip">Receives from · {roles(r().blueprint.collaboration_topology.receives_from.map((x) => x.source_role))}</span>
                <span class="dchip">Consults · {roles(r().blueprint.collaboration_topology.collaborates_with.map((x) => x.target_role))}</span>
                <span class="dchip">Hands off to · {roles(r().blueprint.collaboration_topology.hands_off_to.map((x) => x.target_role))}</span>
              </div>
            </>
          )}
        </Show>
      </Show>
      <Show when={compiled()}>
        {(c) => (
          <Dialog
            title={`Compiled prompt · ${props.agent.name} v${c().rev}`}
            subtitle={`About ${c().approx_tokens.toLocaleString()} tokens across ${c().layers.length} layers. Cached layers are billed at the cached rate.`}
            size="editor"
            onClose={() => setCompiled(null)}
            footer={
              <Button variant="secondary" onClick={() => setCompiled(null)}>
                Close
              </Button>
            }
          >
            <div class="col" style={{ gap: '14px' }}>
              <For each={c().layers}>
                {(l) => (
                  <section class="col" style={{ gap: '6px' }}>
                    <div class="row" style={{ gap: '8px' }}>
                      <span class="overline">
                        Layer {l.layer} · {l.name}
                      </span>
                      <span class="badge" data-tone={l.cached ? 'done' : undefined}>
                        {l.cached ? 'Cached' : 'Live'}
                      </span>
                    </div>
                    <pre class="code-block" style={{ margin: 0, 'max-height': '260px', overflow: 'auto', 'white-space': 'pre-wrap' }}>
                      {l.text}
                    </pre>
                  </section>
                )}
              </For>
              <span style={{ 'font-size': '12.5px', color: 'var(--ink-secondary)' }}>
                Tools: <span class="num-mono">{c().tools.join(', ') || 'none'}</span>
              </span>
            </div>
          </Dialog>
        )}
      </Show>
    </section>
  );
}

function History(props: { agent: Agent }) {
  const taskId = () => props.agent.current_task_id ?? office.turns[props.agent.id]?.task_id ?? null;
  const [data] = createResource(taskId, async (id) => query({ type: 'GetTaskHistory', task_id: id }, 'TaskHistory'));
  return (
    <section aria-label="History">
      <Show when={taskId()} fallback={<p style={{ margin: 0, color: 'var(--ink-muted)', 'font-size': '13px' }}>{props.agent.name} has no task history yet.</p>}>
        <Show when={data()} fallback={<Skeleton height="160px" />}>
          {(h) => (
            <ol class="history">
              <For each={[...h().items].sort((x, y) => x.ts - y.ts)} fallback={<li style={{ display: 'block', color: 'var(--ink-muted)' }}>Nothing recorded yet.</li>}>
                {(it) => (
                  <li>
                    <span class="num-mono">{clock(it.ts)}</span>
                    <span>
                      <strong style={{ 'font-weight': 600 }}>{historyLabel(it.kind)}</strong>
                      <span style={{ color: 'var(--ink-secondary)' }}>
                        {(() => {
                          const who = historyActor(it.actor, props.agent.id, (id) => agentName(office, id));
                          return `${who ? ` ${who}` : ''} · ${it.summary}`;
                        })()}
                      </span>
                    </span>
                    <span class="num-mono">{it.cost_usd ? money(it.cost_usd) : '—'}</span>
                  </li>
                )}
              </For>
            </ol>
          )}
        </Show>
      </Show>
    </section>
  );
}


