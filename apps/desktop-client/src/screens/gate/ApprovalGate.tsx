// Approval gate (Approval-Gate artboard, plan P2.7): the documents under review in tabs, the
// Scrum Master's pre-check, what approving unlocks, and your decision with a note.

import { A, useNavigate, useParams } from '@solidjs/router';
import { createEffect, createMemo, createResource, createSignal, For, on, Show } from 'solid-js';
import { Initial } from '../../components/product/Agent';
import { DocumentBody } from '../../components/product/Markdown';
import { hashHref, ROUTES } from '../../components/shell/nav';
import { WaitForOffice } from '../../components/shell/Wait';
import { Button } from '../../components/ui/Button';
import { Notice, Skeleton } from '../../components/ui/Feedback';
import { TextArea } from '../../components/ui/Field';
import { Checkbox } from '../../components/ui/Selection';
import { Icon } from '../../design/Icon';
import { clock, elapsed, listJoin, money, plural } from '../../lib/format';
import type { GateDocument, GateReview } from '../../protocol';
import { now, office, query, request } from '../../stores/office';
import { agentsInOrder, isScrumMaster } from '../../stores/selectors';
import { toast, toastError } from '../../stores/ui';
import {
  approveLabel,
  authorNames,
  docBy,
  docFileName,
  gateHeadline,
  gateStage,
  gateState,
  gateWhy,
  noteTarget,
  sendBackLine,
  STAGE_LABEL,
  STAGE_NOUN,
  unlockGroups,
  unlockTaskLine,
  type GateStage,
} from './model';
import './gate.css';

export default function ApprovalGate() {
  const params = useParams<{ gateId: string }>();
  return (
    <WaitForOffice needProject>
      <Show when={params.gateId} keyed>
        {(id) => <GatePage taskId={id} />}
      </Show>
    </WaitForOffice>
  );
}

const NEXT_LINE: Record<GateStage, string> = {
  requirements: 'Design starts now.',
  blueprint: 'The build starts now.',
  delivery: 'The team wraps up the project.',
  route: 'The handoff goes through.',
  other: 'The team carries on.',
};

function GatePage(props: { taskId: string }) {
  // Fetch again when the gate or one of its inputs moves (a rework rewrites the documents).
  const version = () => {
    const t = office.tasks[props.taskId];
    if (!t) return 'unknown';
    const inputs = t.depends_on.map((d) => `${office.tasks[d]?.status ?? ''}:${office.tasks[d]?.rework_count ?? 0}`);
    return [t.status, ...inputs].join('|');
  };
  const [data, { refetch }] = createResource(
    () => ({ id: props.taskId, v: version() }),
    (k) => query({ type: 'GetGateReview', task_id: k.id }, 'GateReview').then((r) => r.review),
  );

  return (
    <div class="page gate-page">
      <Show
        when={!data.error || data.latest}
        fallback={
          <Notice
            tone="error"
            title="This gate did not load"
            action={
              <span class="row" style={{ gap: '8px' }}>
                <Button size="sm" onClick={() => void refetch()}>
                  Try again
                </Button>
                <A href={ROUTES.office} class="btn btn--ghost btn--sm">
                  Back to the office
                </A>
              </span>
            }
          >
            {data.error instanceof Error ? data.error.message : String(data.error)}
          </Notice>
        }
      >
        <Show when={data.latest} fallback={<GateSkeleton />}>
          {(r) => <GateView review={r()} />}
        </Show>
      </Show>
    </div>
  );
}

function GateSkeleton() {
  return (
    <div class="col" style={{ gap: '16px' }} aria-busy="true" aria-label="Loading the gate">
      <Skeleton height="96px" />
      <div class="gate-body">
        <Skeleton height="420px" style={{ flex: '999 1 620px' }} />
        <Skeleton height="420px" style={{ flex: '1 1 320px' }} />
      </div>
    </div>
  );
}

function GateView(props: { review: GateReview }) {
  const navigate = useNavigate();
  const r = () => props.review;
  const stage = createMemo(() => gateStage(r().task));
  const state = createMemo(() => gateState(r().task));
  const sm = () => agentsInOrder(office).find((a) => isScrumMaster(a))?.name ?? 'the Scrum Master';
  const authors = createMemo(() => authorNames(r().deliverables, office.agents));
  const target = createMemo(() => noteTarget(stage(), r().documents));
  const unlocks = createMemo(() => unlockGroups(r().unlocks, office.agents));
  const open = createMemo(() => r().deliverables.filter((d) => d.status !== 'DONE'));

  // Documents: keep the selected tab across refreshes, by path.
  const [tab, setTab] = createSignal<string | null>(null);
  const current = createMemo<GateDocument | null>(() => r().documents.find((d) => d.path === tab()) ?? r().documents[0] ?? null);

  const [note, setNote] = createSignal('');
  const [append, setAppend] = createSignal(true);
  const [noteErr, setNoteErr] = createSignal<string | null>(null);
  const [busy, setBusy] = createSignal<'approve' | 'back' | null>(null);
  let noteEl: HTMLTextAreaElement | undefined;
  createEffect(on(note, () => setNoteErr(null), { defer: true }));

  async function decide(approved: boolean) {
    const text = note().trim();
    if (!approved && !text) {
      setNoteErr('Say what to change, so the team knows what to fix.');
      noteEl?.focus();
      return;
    }
    setBusy(approved ? 'approve' : 'back');
    try {
      await request({
        type: 'ApproveGate',
        task_id: r().task.id,
        approved,
        feedback: text || null,
        append_to_doc: append() && text && target() ? target() : null,
      });
      const noun = STAGE_NOUN[stage()];
      toast({
        text: approved ? `Approved ${noun}. ${NEXT_LINE[stage()]}` : `Sent ${noun} back to ${authors().length ? listJoin(authors()) : 'the authors'} with your note.`,
        tone: 'success',
      });
      navigate(ROUTES.office);
    } catch (e) {
      toastError(e, approved ? 'Could not approve' : 'Could not send it back');
    } finally {
      setBusy(null);
    }
  }

  const headline = () => {
    if (state() === 'approved') return `You approved ${STAGE_NOUN[stage()]}`;
    if (state() === 'pending') return `${STAGE_LABEL[stage()]} sign-off comes later`;
    return gateHeadline(stage(), r().task, r().deliverables);
  };
  const why = () => {
    if (state() === 'approved') return `Approved at ${clock(r().task.completed_at)}. The work it held is under way.`;
    if (state() === 'pending') {
      const keys = open().map((d) => d.key);
      return keys.length
        ? `${listJoin(keys)} ${keys.length === 1 ? 'is' : 'are'} still in progress. You can read the drafts here meanwhile.`
        : 'Its inputs are finished; the gate opens at the next step.';
    }
    return gateWhy(stage(), sm());
  };

  let tabList: HTMLDivElement | undefined;
  function onTabKey(e: KeyboardEvent) {
    const docs = r().documents;
    const i = docs.findIndex((d) => d.path === current()?.path);
    let next = -1;
    if (e.key === 'ArrowRight') next = (i + 1) % docs.length;
    else if (e.key === 'ArrowLeft') next = (i - 1 + docs.length) % docs.length;
    else if (e.key === 'Home') next = 0;
    else if (e.key === 'End') next = docs.length - 1;
    if (next < 0) return;
    e.preventDefault();
    setTab(docs[next].path);
    queueMicrotask(() => tabList?.querySelector<HTMLButtonElement>('[aria-selected="true"]')?.focus());
  }
  const tabId = (i: number) => `gate-tab-${i}`;

  return (
    <>
      <header class="gate-head" data-state={state()}>
        <span class="gate-head__gem" aria-hidden="true">
          <Show
            when={state() === 'approved'}
            fallback={
              <svg width="20" height="20" viewBox="0 0 12 12">
                <path d="M6 0.8 11.2 6 6 11.2 0.8 6z" />
              </svg>
            }
          >
            <svg width="22" height="22" viewBox="0 0 16 16">
              <path d="M3.5 8.4 6.4 11.2 12.5 5" />
            </svg>
          </Show>
        </span>
        <div class="gate-head__text">
          <span class="gate-overline">
            Approval gate · {STAGE_LABEL[stage()]}
            {state() === 'approved' ? ' · approved' : ''}
          </span>
          <h1 class="gate-title">{headline()}</h1>
          <p class="gate-why">{why()}</p>
        </div>
        <dl class="gate-stats">
          <Show
            when={state() === 'waiting' && r().approval}
            fallback={
              <>
                <dt>{state() === 'approved' ? 'Approved' : 'Waiting on'}</dt>
                <dd>{state() === 'approved' ? clock(r().task.completed_at) : plural(open().length, 'task')}</dd>
              </>
            }
          >
            {(a) => (
              <>
                <dt>Waiting</dt>
                <dd aria-label={`Waiting for ${elapsed(now() - a().created_at)}`}>{elapsed(now() - a().created_at)}</dd>
              </>
            )}
          </Show>
          <dt>Spent so far</dt>
          <dd>{money(r().spent_usd)}</dd>
        </dl>
      </header>

      <div class="gate-body">
        <section class="gate-docs" aria-label="Deliverables">
          <Show
            when={r().documents.length}
            fallback={
              <div class="gate-empty">
                <Icon name="document" size={24} />
                <p class="gate-empty__title">No documents to read yet</p>
                <p class="gate-muted">The documents appear here as {listJoin(authors()) || 'the team'} write them.</p>
                <ul class="gate-inputs">
                  <For each={r().deliverables}>
                    {(d) => (
                      <li>
                        <span class="gate-key">{d.key}</span> {d.title}
                        <span class="gate-muted"> · {d.status === 'DONE' ? 'done' : 'in progress'}</span>
                      </li>
                    )}
                  </For>
                </ul>
              </div>
            }
          >
            <div class="gate-tabs" role="tablist" aria-label="Deliverables to review" ref={tabList} onKeyDown={onTabKey}>
              <For each={r().documents}>
                {(d, i) => (
                  <button
                    type="button"
                    role="tab"
                    id={tabId(i())}
                    class="gate-tab"
                    aria-selected={current()?.path === d.path ? 'true' : 'false'}
                    aria-controls="gate-panel"
                    tabIndex={current()?.path === d.path ? 0 : -1}
                    onClick={() => setTab(d.path)}
                  >
                    <span class="gate-tab__name">{docFileName(d.path)}</span>
                    <span class="gate-tab__by">{docBy(d, office.agents)}</span>
                  </button>
                )}
              </For>
            </div>
            <Show when={current()} keyed>
              {(d) => (
                <div
                  id="gate-panel"
                  class="gate-panel"
                  role="tabpanel"
                  tabIndex={0}
                  aria-labelledby={tabId(r().documents.findIndex((x) => x.path === d.path))}
                >
                  <div class="gate-panel__meta">
                    <span class="gate-panel__path">{d.path}</span>
                    <Show when={d.doc_id}>
                      {(id) => (
                        <a class="gate-link" href={hashHref(ROUTES.doc(id()))}>
                          Open in the library
                        </a>
                      )}
                    </Show>
                  </div>
                  <Show when={d.truncated}>
                    <Notice tone="info">This file is long, so only its first 256 KB is shown. Open it in the workspace for the rest.</Notice>
                  </Show>
                  <div class="gate-panel__body">
                    <DocumentBody path={d.path} source={d.content} />
                  </div>
                </div>
              )}
            </Show>
          </Show>
        </section>

        <aside class="gate-aside" aria-label="Decision">
          <section class="gate-card" aria-labelledby="gate-check-h">
            <h2 id="gate-check-h" class="gate-card__title">
              {sm().charAt(0).toUpperCase() + sm().slice(1)}’s pre-check
            </h2>
            <ul class="gate-checks">
              <For each={r().checks}>
                {(c) => (
                  <li data-passed={c.passed ? 'true' : 'false'}>
                    <svg width="16" height="16" viewBox="0 0 16 16" role="img" aria-label={c.passed ? 'Passed' : 'Needs your call'}>
                      <circle cx="8" cy="8" r="7" />
                      <Show when={c.passed} fallback={<path d="M8 4.6v4.2M8 11.2h.01" />}>
                        <path d="M4.8 8.2 7 10.3 11.2 6" />
                      </Show>
                    </svg>
                    <span>{c.text}</span>
                  </li>
                )}
              </For>
            </ul>
          </section>

          <section class="gate-card" aria-labelledby="gate-unlock-h">
            <h2 id="gate-unlock-h" class="gate-card__title">
              {state() === 'approved' ? 'Unlocked by your approval' : 'Unlocks when you approve'}
            </h2>
            <Show when={unlocks().groups.length || unlocks().gates.length} fallback={<p class="gate-muted">Nothing else waits on this gate.</p>}>
              <For each={unlocks().groups}>
                {(g) => (
                  <div class="gate-unlock">
                    <Initial name={g.name} tint={g.tint ?? 'var(--tint-stone)'} size={28} />
                    <span class="gate-unlock__text">
                      <span class="gate-unlock__who">
                        {g.name} <span>· {plural(g.tasks.length, 'task')}</span>
                      </span>
                      <span class="gate-unlock__tasks">{unlockTaskLine(g.tasks)}</span>
                    </span>
                  </div>
                )}
              </For>
              <For each={unlocks().gates}>
                {(title) => (
                  <div class="gate-unlock gate-unlock--gate">
                    <span class="gate-unlock__gem" aria-hidden="true">
                      <svg width="12" height="12" viewBox="0 0 12 12">
                        <path d="M6 0.8 11.2 6 6 11.2 0.8 6z" />
                      </svg>
                    </span>
                    <span class="gate-unlock__tasks">Then the {title.toLowerCase()} waits for you.</span>
                  </div>
                )}
              </For>
            </Show>
          </section>

          <section class="gate-card" aria-labelledby="gate-decide-h">
            <h2 id="gate-decide-h" class="gate-card__title">
              Your decision
            </h2>
            <Show
              when={state() === 'waiting'}
              fallback={
                <>
                  <p class="gate-muted">
                    {state() === 'approved'
                      ? 'You already approved this gate. Your decision is in DECISION_LOG.md.'
                      : 'You can approve or send this back once its work is finished. A toast and a desktop notification tell you when.'}
                  </p>
                  <A href={ROUTES.office} class="btn btn--secondary">
                    Back to the office
                  </A>
                </>
              }
            >
              <label for="gate-note" class="gate-label">
                Note to the team
              </label>
              <TextArea
                ref={noteEl}
                id="gate-note"
                class="gate-note"
                rows={3}
                value={note()}
                placeholder={`Optional when you approve. Required to send ${STAGE_NOUN[stage()]} back.`}
                invalid={!!noteErr()}
                aria-describedby={noteErr() ? 'gate-note-err' : undefined}
                onInput={(e) => setNote(e.currentTarget.value)}
              />
              <Show when={noteErr()}>
                <span id="gate-note-err" class="field__error" role="alert">
                  <Icon name="info" size={16} />
                  {noteErr()}
                </span>
              </Show>
              <Show when={target()}>
                {(t) => <Checkbox decision checked={append()} onChange={setAppend} label={`Add the note to ${docFileName(t())}`} />}
              </Show>
              <div class="gate-actions">
                <Button variant="decision" size="lg" busy={busy() === 'approve'} disabled={!!busy()} onClick={() => void decide(true)}>
                  <Show when={busy() !== 'approve'}>
                    <svg class="gate-check-icon" width="16" height="16" viewBox="0 0 16 16" aria-hidden="true">
                      <path d="M3.5 8.4 6.4 11.2 12.5 5" />
                    </svg>
                  </Show>
                  {approveLabel(stage())}
                </Button>
                <Button size="lg" busy={busy() === 'back'} disabled={!!busy()} onClick={() => void decide(false)}>
                  Send back with note
                </Button>
              </div>
              <span class="gate-fine">{sendBackLine(authors())}</span>
            </Show>
          </section>
        </aside>
      </div>
    </>
  );
}
