import { createMemo, createSignal, For, onMount, Show } from 'solid-js';
import { useOverlays } from '../../components/shell/nav';
import { AgentAvatar, Initial, StatusPill } from '../../components/product/Agent';
import { AgentPicker } from '../../components/product/AgentPicker';
import { Button } from '../../components/ui/Button';
import { EmptyState } from '../../components/ui/Feedback';
import { Drawer } from '../../components/ui/Overlay';
import { Icon } from '../../design/Icon';
import { clock, listJoin } from '../../lib/format';
import type { Agent, Approval, DirectiveScope } from '../../protocol';
import { CommandError, now, office, request } from '../../stores/office';
import { engineDetail, shortRole, stateLabel, visibleState } from '../../stores/selectors';
import { toast, toastError } from '../../stores/ui';
import './drawers.css';

interface ChatLine {
  from: 'agent' | 'you' | 'note';
  text: string;
  at: number;
}

/** Messages typed in a tap, kept while the app runs (they reach the agent as directives). */
const chats = new Map<string, ChatLine[]>();

/**
 * Tap on the shoulder (Tap-Shoulder artboard, plan P2.10): pause the agent at a safe step
 * boundary, tell it what to change, remember it for the task or as a permanent rule, then resume
 * or discard the turn and reassign. With `?mode=question` it answers an agent's question instead.
 */
export default function TapDrawer(props: { agentId: string }) {
  const overlays = useOverlays();
  const agent = () => office.agents[props.agentId];
  const approval = (): Approval | undefined => {
    const id = overlays.params.approval;
    if (id && office.approvals[id]) return office.approvals[id];
    if (overlays.params.mode === 'question') {
      return Object.values(office.approvals).find((a) => a.kind === 'QUESTION' && a.agent_id === props.agentId);
    }
    return undefined;
  };
  return (
    <Show
      when={agent()}
      fallback={
        <Drawer label="Tap on the shoulder" onClose={overlays.closePanel} head={<strong>Tap on the shoulder</strong>}>
          <EmptyState icon="tap" title="This agent has left the office">
            There is nobody to tap.
          </EmptyState>
        </Drawer>
      }
    >
      {(a) => (
        <Show when={approval()} fallback={<Tap agent={a()} />}>
          {(q) => <Question agent={a()} approval={q()} />}
        </Show>
      )}
    </Show>
  );
}

function Head(props: { agent: Agent; children?: unknown }) {
  const overlays = useOverlays();
  const a = () => props.agent;
  const task = () => (a().current_task_id ? office.tasks[a().current_task_id!] : undefined);
  return (
    <div class="dhead__row">
      <AgentAvatar name={a().name} tint={a().avatar_tint} state={visibleState(a())} size={46} halo />
      <div class="grow" style={{ 'min-width': 0 }}>
        <h2 class="dhead__name">{a().name}</h2>
        <p class="dhead__sub ellipsis">
          {a().title}
          {task() ? ` · ${task()!.key} ${task()!.title}` : ''}
        </p>
      </div>
      <StatusPill state={visibleState(a())} label={`${stateLabel(visibleState(a()))} · ${engineDetail(a())}`} />
      <button type="button" class="btn btn--plain btn--icon" aria-label="Close" onClick={overlays.closePanel}>
        <Icon name="close" size={20} />
      </button>
    </div>
  );
}

function Bubble(props: { line: ChatLine; agent: Agent }) {
  return (
    <Show
      when={props.line.from !== 'note'}
      fallback={<p style={{ margin: 0, 'text-align': 'center', 'font-size': '12px', color: 'var(--ink-muted)' }}>{props.line.text}</p>}
    >
      <div class={`chat-row${props.line.from === 'you' ? ' chat-row--you' : ''}`}>
        <Show when={props.line.from === 'you'} fallback={<Initial name={props.agent.name} tint={props.agent.avatar_tint} size={28} />}>
          <span class="chat-row__you" aria-hidden="true">
            You
          </span>
        </Show>
        <div class="chat-row__body">
          <span class="chat-row__meta">
            <strong>{props.line.from === 'you' ? 'You' : props.agent.name}</strong> · {clock(props.line.at)}
          </span>
          <p class={`bubble chat-row__text${props.line.from === 'you' ? ' bubble--you' : ''}`}>{props.line.text}</p>
        </div>
      </div>
    </Show>
  );
}

function Tap(props: { agent: Agent }) {
  const overlays = useOverlays();
  const a = () => props.agent;
  const task = () => (a().current_task_id ? office.tasks[a().current_task_id!] : undefined);
  const turn = () => office.turns[a().id];
  const [pause, setPause] = createSignal<{ latency: number; leases: string[] } | null>(null);
  const [pausing, setPausing] = createSignal(false);
  const [lines, setLines] = createSignal<ChatLine[]>(chats.get(a().id) ?? []);
  const [draft, setDraft] = createSignal('');
  const [scope, setScope] = createSignal<DirectiveScope>('TASK');
  const [busy, setBusy] = createSignal<string | null>(null);
  const [picking, setPicking] = createSignal<HTMLElement | null>(null);
  const wasWorking = visibleState(props.agent) === 'working';

  const push = (l: ChatLine) => {
    const next = [...lines(), l];
    setLines(next);
    chats.set(a().id, next);
  };

  // The tap itself: interrupt a working agent once, when the drawer opens.
  onMount(async () => {
    if (!wasWorking && a().state !== 'BLOCKED') return;
    if (a().state === 'PAUSED_HITL') return;
    setPausing(true);
    try {
      const r = await request({ type: 'InterruptAgent', agent_id: a().id, directive: null });
      if (r?.kind === 'Interrupted') setPause({ latency: r.latency_ms, leases: r.lease_paths });
    } catch (e) {
      if (!(e instanceof CommandError && e.code === 'ERR_INVALID_ARGUMENT')) toastError(e, `Could not pause ${a().name}`);
    } finally {
      setPausing(false);
    }
  });

  const summary = createMemo(() => {
    const t = task();
    const p = t?.progress;
    const files = turn()?.files ?? [];
    const step = p ? (p.label ?? p.steps[p.current]) : null;
    const pending = files.filter((f) => f.action !== 'DELETED');
    const fileText = pending.length
      ? `${listJoin(pending.slice(0, 2).map((f) => `${f.path.split('/').pop()} (${f.added} lines)`))}${pending.length > 2 ? ` and ${pending.length - 2} more` : ''}, not committed`
      : null;
    if (!t) return `I’m free right now. Anything you tell me applies to my next task.`;
    return `Paused.${step ? ` I was on “${step}”` : ` I was working on ${t.key}`}${fileText ? ` — ${fileText}` : ''}. What should change?`;
  });

  const heldEdits = () => (turn()?.files ?? []).filter((f) => f.action !== 'DELETED').length;
  const combined = () => [...lines().filter((l) => l.from === 'you').map((l) => l.text), draft().trim()].filter(Boolean).join('\n');

  const send = async () => {
    const text = draft().trim();
    if (!text) return;
    setBusy('send');
    try {
      await request({ type: 'InterruptAgent', agent_id: a().id, directive: text });
      push({ from: 'you', text, at: Date.now() });
      push({ from: 'note', text: `${a().name} reads this before the next step.`, at: Date.now() });
      setDraft('');
    } catch (e) {
      toastError(e, 'Could not send');
    } finally {
      setBusy(null);
    }
  };

  const resume = async () => {
    setBusy('resume');
    const directive = combined() || null;
    try {
      await request({ type: 'ResumeAgent', agent_id: a().id, directive, scope: scope() });
      chats.delete(a().id);
      toast(
        directive && scope() === 'RULE'
          ? `${a().name} is back at work. The rule is saved as prompt v${a().current_rev + 1}.`
          : `${a().name} is back at work${directive ? ' with your directive' : ''}.`,
      );
      overlays.closePanel();
    } catch (e) {
      toastError(e, `Could not resume ${a().name}`);
    } finally {
      setBusy(null);
    }
  };

  const discard = async (to: Agent | null) => {
    setBusy('discard');
    try {
      await request({ type: 'DiscardTurnAndReassign', agent_id: a().id, to_agent_id: to?.id ?? null });
      chats.delete(a().id);
      toast(to ? `The turn was discarded and ${task()?.key ?? 'the task'} went to ${to.name}.` : 'The turn was discarded and the task is back in the queue.');
      overlays.closePanel();
    } catch (e) {
      toastError(e, 'Could not discard the turn');
    } finally {
      setBusy(null);
    }
  };

  return (
    <>
      <Drawer
        label={`Tap ${a().name} on the shoulder`}
        onClose={overlays.closePanel}
        bodyStyle={{ gap: '14px' }}
        head={
          <div class="dhead">
            <Head agent={a()} />
            <div class="tap-pause" role="status">
              <Icon name="tap" size={16} />
              <span>
                <Show
                  when={!pausing()}
                  fallback={
                    <>
                      <strong style={{ 'font-weight': 600 }}>Tapping {a().name}’s shoulder…</strong> Waiting for a safe step boundary.
                    </>
                  }
                >
                  <Show
                    when={pause() || a().state === 'PAUSED_HITL'}
                    fallback={
                      <>
                        <strong style={{ 'font-weight': 600 }}>{a().name} is not working right now.</strong> What you write applies to the next task, or as a permanent rule.
                      </>
                    }
                  >
                    <strong style={{ 'font-weight': 600 }}>You tapped {a().name}’s shoulder.</strong>
                    <Show when={pause()}>
                      {(p) => (
                        <>
                          {' '}
                          The stream closed in <span class="num-mono">{Math.round(p().latency)} ms</span> at a safe step boundary.
                        </>
                      )}
                    </Show>{' '}
                    {heldEdits() ? `${heldEdits() === 2 ? 'Two' : heldEdits()} uncommitted ${heldEdits() === 1 ? 'edit' : 'edits'} ${heldEdits() === 1 ? 'is' : 'are'} on hold` : 'Nothing is lost'}
                    {pause()?.leases.length ? ` and the write lease on ${listJoin(pause()!.leases.map((l) => l.split('/').pop() ?? l))} is released` : ''}. Budget use is paused for this desk.
                  </Show>
                </Show>
              </span>
            </div>
          </div>
        }
        footer={
          <div class="col" style={{ gap: '12px', width: '100%' }}>
            <div class="field">
              <label for="tap-more" class="field__label">
                {lines().some((l) => l.from === 'you') ? 'Add to your directive' : `Tell ${a().name} what to change`}
              </label>
              <div class="row" style={{ gap: '8px', 'align-items': 'flex-end' }}>
                <textarea
                  id="tap-more"
                  class="textarea grow"
                  rows="2"
                  data-autofocus
                  placeholder={lines().some((l) => l.from === 'you') ? `Optional — anything else ${a().name} should know before resuming` : `For example: use Zustand instead of Redux for board state`}
                  value={draft()}
                  onInput={(e) => setDraft(e.currentTarget.value)}
                  onKeyDown={(e) => {
                    if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) {
                      e.preventDefault();
                      void send();
                    }
                  }}
                />
                <Button variant="secondary" busy={busy() === 'send'} disabled={!draft().trim() || !!busy()} onClick={send} title="Send now (Ctrl+Enter)">
                  Send
                </Button>
              </div>
            </div>
            <fieldset style={{ margin: 0, padding: 0, border: 0, display: 'flex', 'flex-direction': 'column', gap: '6px' }}>
              <legend class="field__label" style={{ padding: 0, 'margin-bottom': '6px' }}>
                Remember this as
              </legend>
              <label class="choice choice--decision" data-checked={scope() === 'TASK' ? 'true' : 'false'}>
                <input type="radio" name="tap-scope" value="TASK" checked={scope() === 'TASK'} onChange={() => setScope('TASK')} />
                <span class="choice__body">
                  <span class="choice__title">This task only</span>
                  <span class="choice__desc">Injected as a high-priority override{task() ? ` for ${task()!.key}` : ' for the next task'}.</span>
                </span>
              </label>
              <label class="choice choice--decision" data-checked={scope() === 'RULE' ? 'true' : 'false'}>
                <input type="radio" name="tap-scope" value="RULE" checked={scope() === 'RULE'} onChange={() => setScope('RULE')} />
                <span class="choice__body">
                  <span class="choice__title">Add to {a().name}’s permanent rules</span>
                  <span class="choice__desc">
                    Saves prompt v{a().current_rev + 1}
                    {combined() ? ` with “${combined().split('\n')[0].slice(0, 80)}${combined().length > 80 ? '…' : ''}”` : ''}. Roll back any time.
                  </span>
                </span>
              </label>
            </fieldset>
            <div class="row" style={{ 'flex-wrap': 'wrap', gap: '8px' }}>
              <Button variant="decision" icon="play" busy={busy() === 'resume'} disabled={!!busy() || (scope() === 'RULE' && !combined())} onClick={resume}>
                Resume {a().name}
              </Button>
              <Button variant="secondary" onClick={() => overlays.inspect(a().id)}>
                Back to inspector
              </Button>
              <span style={{ flex: '1 1 auto' }} />
              <Show when={task()}>
                <Button variant="danger-ghost" busy={busy() === 'discard'} disabled={!!busy()} onClick={(e) => setPicking(e.currentTarget)}>
                  Discard turn &amp; reassign
                </Button>
              </Show>
            </div>
          </div>
        }
      >
        <div class="chat" aria-live="polite">
          <Bubble line={{ from: 'agent', text: summary(), at: pause() ? now() : (turn()?.ended_at ?? turn()?.started_at ?? now()) }} agent={a()} />
          <For each={lines()}>{(l) => <Bubble line={l} agent={a()} />}</For>
        </div>
        <Show when={task()?.progress?.steps.length}>
          <section class="col" style={{ gap: '8px' }}>
            <h3 class="overline" style={{ margin: 0 }}>
              {a().name}’s plan for {task()!.key}
            </h3>
            <ol class="plan-list">
              <For each={task()!.progress!.steps}>
                {(s, i) => (
                  <li data-state={i() < task()!.progress!.current ? 'done' : i() === task()!.progress!.current ? 'now' : 'next'}>
                    <span class="num-mono" style={{ 'font-size': '12px', color: 'var(--ink-muted)', width: '18px' }}>
                      {i() + 1}
                    </span>
                    <span>{s}</span>
                  </li>
                )}
              </For>
              <Show when={combined()}>
                <li data-state="new">
                  <Icon name="tap" size={16} />
                  <span>Your directive comes first when {a().name} resumes.</span>
                </li>
              </Show>
            </ol>
          </section>
        </Show>
      </Drawer>
      <Show when={picking()}>
        {(anchor) => (
          <AgentPicker
            anchor={anchor()}
            label={`Give ${task()?.key ?? 'the task'} to`}
            exclude={[a().id]}
            role={task()?.assigned_role}
            onClose={() => setPicking(null)}
            onPick={(to) => {
              setPicking(null);
              void discard(to);
            }}
          />
        )}
      </Show>
    </>
  );
}

/** "Nora asks you questions" (plan §1.6 gap): the tap drawer in question mode. */
function Question(props: { agent: Agent; approval: Approval }) {
  const overlays = useOverlays();
  const a = () => props.agent;
  const payload = () => (props.approval.payload ?? {}) as { question?: string; options?: unknown; task_key?: string };
  const options = () => (Array.isArray(payload().options) ? (payload().options as unknown[]).filter((o): o is string => typeof o === 'string') : []);
  const [answer, setAnswer] = createSignal('');
  const [busy, setBusy] = createSignal(false);
  const send = async (text: string) => {
    if (!text.trim()) return;
    setBusy(true);
    try {
      await request({ type: 'ResolveApproval', approval_id: props.approval.id, decision: 'ANSWER', text: text.trim() });
      toast(`${a().name} has your answer and carries on.`);
      overlays.closePanel();
    } catch (e) {
      toastError(e, 'Could not send the answer');
    } finally {
      setBusy(false);
    }
  };
  return (
    <Drawer
      label={`${a().name} asks you a question`}
      onClose={overlays.closePanel}
      bodyStyle={{ gap: '14px' }}
      head={
        <div class="dhead">
          <Head agent={a()} />
          <div class="tap-pause" role="status">
            <Icon name="ask" size={16} />
            <span>
              <strong style={{ 'font-weight': 600 }}>
                {a().name} ({shortRole(a())}) asks you a question
                {payload().task_key ? ` about ${payload().task_key}` : ''}.
              </strong>{' '}
              The task waits for your answer; nothing else is paused.
            </span>
          </div>
        </div>
      }
      footer={
        <div class="col" style={{ gap: '12px', width: '100%' }}>
          <div class="field">
            <label for="q-answer" class="field__label">
              Your answer
            </label>
            <textarea id="q-answer" class="textarea" rows="3" data-autofocus value={answer()} onInput={(e) => setAnswer(e.currentTarget.value)} />
          </div>
          <div class="row" style={{ gap: '8px' }}>
            <Button variant="decision" busy={busy()} disabled={!answer().trim() || busy()} onClick={() => send(answer())}>
              Send answer
            </Button>
            <Button variant="secondary" onClick={overlays.closePanel}>
              Later
            </Button>
          </div>
        </div>
      }
    >
      <div class="chat">
        <Bubble line={{ from: 'agent', text: payload().question ?? 'I have a question about the task.', at: props.approval.created_at }} agent={a()} />
      </div>
      <Show when={options().length}>
        <div class="col" style={{ gap: '8px' }}>
          <span class="overline">Suggested answers</span>
          <div class="row" style={{ 'flex-wrap': 'wrap', gap: '8px' }}>
            <For each={options()}>
              {(o) => (
                <Button variant="secondary" size="sm" disabled={busy()} onClick={() => setAnswer(o)}>
                  {o}
                </Button>
              )}
            </For>
          </div>
        </div>
      </Show>
    </Drawer>
  );
}
