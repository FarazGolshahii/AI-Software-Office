// Project delivered (Complete artboard, plan P2.20): the hero with the integration branch, the
// four KPI tiles, verification, what you got, cost by employee, how it went and open questions.
// "Review the diff" opens a side-by-side merge view of the branch (`?view=diff`).

import { A, useParams, useSearchParams } from '@solidjs/router';
import { createMemo, createResource, createSignal, For, onMount, Show } from 'solid-js';
import { CodeView } from '../../components/product/CodeView';
import { SideBySideDiff } from '../../components/product/DiffView';
import { ROUTES, hashHref } from '../../components/shell/nav';
import { WaitForOffice } from '../../components/shell/Wait';
import { Button } from '../../components/ui/Button';
import { Notice, Skeleton } from '../../components/ui/Feedback';
import { SearchInput } from '../../components/ui/Field';
import { Dialog } from '../../components/ui/Overlay';
import { Icon } from '../../design/Icon';
import { dayClock, listJoin, plural } from '../../lib/format';
import { canPickPaths, copyText, revealPath } from '../../lib/native';
import type { DeliveryReport, DiffFile } from '../../protocol';
import { now, office, query, switchToProject } from '../../stores/office';
import { toast, toastError } from '../../stores/ui';
import { costRows, deliveryKpis, heroLine, mergeCommand, outputGroups, timelineRows } from './model';
import './delivered.css';

export default function Delivered() {
  const params = useParams<{ id: string }>();
  return (
    <WaitForOffice>
      <Show when={params.id} keyed>
        {(id) => <DeliveredPage projectId={id} />}
      </Show>
    </WaitForOffice>
  );
}

function DeliveredPage(props: { projectId: string }) {
  const [params, setParams] = useSearchParams<{ view?: string }>();
  // Follow this project, so names, the top bar and the ledger match the report.
  onMount(() => {
    if (office.project?.id !== props.projectId) {
      void switchToProject(props.projectId).catch((e) => toastError(e, 'Could not open the project'));
    }
  });
  const version = () => {
    if (office.project?.id !== props.projectId) return 'other';
    const done = Object.values(office.tasks).filter((t) => t.status === 'DONE').length;
    return `${office.project.status}:${done}`;
  };
  const [data, { refetch }] = createResource(
    () => ({ id: props.projectId, v: version() }),
    (k) => query({ type: 'GetDeliveryReport', project_id: k.id }, 'DeliveryReport').then((r) => r.report),
  );

  return (
    <div class="page dlv">
      <Show
        when={!data.error || data.latest}
        fallback={
          <Notice
            tone="error"
            title="The delivery report did not load"
            action={
              <span class="row" style={{ gap: '8px' }}>
                <Button size="sm" onClick={() => void refetch()}>
                  Try again
                </Button>
                <A href={ROUTES.desk} class="btn btn--ghost btn--sm">
                  Go to your desk
                </A>
              </span>
            }
          >
            {data.error instanceof Error ? data.error.message : String(data.error)}
          </Notice>
        }
      >
        <Show when={data.latest} fallback={<ReportSkeleton />}>
          {(r) => (
            <>
              <Report report={r()} onDiff={() => setParams({ view: 'diff' })} />
              <Show when={params.view === 'diff'}>
                <DiffDialog report={r()} onClose={() => setParams({ view: undefined }, { replace: true })} />
              </Show>
            </>
          )}
        </Show>
      </Show>
    </div>
  );
}

function ReportSkeleton() {
  return (
    <div class="col" style={{ gap: '16px' }} aria-busy="true" aria-label="Loading the report">
      <Skeleton height="112px" />
      <div class="dlv-kpis">
        <For each={[1, 2, 3, 4]}>{() => <Skeleton height="104px" />}</For>
      </div>
      <Skeleton height="320px" />
    </div>
  );
}

function Report(props: { report: DeliveryReport; onDiff: () => void }) {
  const r = () => props.report;
  const p = () => r().project;
  const delivered = () => p().status === 'COMPLETED' || p().status === 'ARCHIVED';
  const names = () => office.agents;
  const byRole = (role: string) => Object.values(office.agents).filter((a) => a.role === role);
  const qa = () => byRole('QA_TESTER')[0]?.name ?? null;
  const testers = () => [...byRole('QA_TESTER'), ...byRole('SECURITY_AUDITOR')].map((a) => a.name);
  const kpis = createMemo(() => deliveryKpis(r()));
  const outputs = createMemo(() => outputGroups(r().outputs));
  const costs = createMemo(() => costRows(r().by_agent, names()));
  const timeline = createMemo(() => timelineRows(r().timeline, p().budget_limit_usd));

  async function openWorkspace() {
    const path = p().workspace_path;
    if (canPickPaths()) {
      try {
        await revealPath(path);
      } catch (e) {
        toastError(e, 'Could not open the workspace');
      }
      return;
    }
    const ok = await copyText(path);
    toast(ok ? { text: `Copied the workspace path: ${path}` } : { text: `The workspace is ${path}` });
  }

  return (
    <>
      <section class="dlv-hero" data-done={delivered() ? 'true' : 'false'} aria-labelledby="dlv-h">
        <span class="dlv-hero__tile" aria-hidden="true">
          <Show when={delivered()} fallback={<Icon name="clock" size={24} />}>
            <svg width="26" height="26" viewBox="0 0 16 16">
              <path d="M3.5 8.4 6.4 11.2 12.5 5" />
            </svg>
          </Show>
        </span>
        <div class="dlv-hero__text">
          <span class="dlv-overline">{delivered() && p().completed_at ? `Delivered ${dayClock(p().completed_at!, now()).includes(' ') ? 'on' : 'at'} ${dayClock(p().completed_at!, now())}` : 'Still building'}</span>
          <h1 id="dlv-h" class="dlv-title">
            {delivered() ? `${p().name} is built and tested` : `${p().name} is not delivered yet`}
          </h1>
          <p class="dlv-lede">
            {heroLine(r(), delivered() ? qa() : null)} The code is on <code>{r().branch}</code>
            {delivered() ? ', waiting for you to review and merge. Deploying stays with you.' : '. This report fills in as the work finishes.'}
          </p>
        </div>
        <div class="dlv-hero__actions">
          <Button variant="strong" size="lg" onClick={() => void openWorkspace()}>
            Open the workspace
          </Button>
          <Button size="lg" onClick={() => props.onDiff()}>
            Review the diff
          </Button>
          <A href={`${ROUTES.desk}?new=1`} class="btn btn--primary btn--lg">
            Start the next project
          </A>
        </div>
      </section>

      <div class="dlv-kpis">
        <For each={kpis()}>
          {(k) => (
            <div class="dlv-kpi">
              <span class="dlv-kpi__label">{k.label}</span>
              <span class="dlv-kpi__value">
                {k.value} <span>{k.unit}</span>
              </span>
              <Show when={k.meter !== null}>
                <span class="dlv-kpi__meter" role="img" aria-label={`${Math.round((k.meter ?? 0) * 100)} percent of the budget used`}>
                  <span style={{ width: `${Math.round((k.meter ?? 0) * 1000) / 10}%` }} />
                </span>
              </Show>
              <span class="dlv-kpi__note">{k.note}</span>
            </div>
          )}
        </For>
      </div>

      <div class="dlv-body">
        <div class="dlv-main">
          <section class="dlv-card dlv-card--flush" aria-labelledby="dlv-tests-h">
            <div class="dlv-card__head">
              <h2 id="dlv-tests-h" class="dlv-card__title">
                Verification
              </h2>
              <span class="dlv-muted">{testers().length ? `Run by ${listJoin(testers())} in the sandbox, network off` : 'Run in the sandbox, network off'}</span>
            </div>
            <Show when={r().verification.length} fallback={<p class="dlv-empty">No handoff carried test evidence yet.</p>}>
              <ul class="dlv-tests">
                <For each={r().verification}>
                  {(t) => (
                    <li data-passed={t.passed ? 'true' : 'false'}>
                      <svg width="18" height="18" viewBox="0 0 16 16" aria-hidden="true">
                        <circle cx="8" cy="8" r="7" />
                        <Show when={t.passed} fallback={<path d="M5.6 5.6l4.8 4.8M10.4 5.6l-4.8 4.8" />}>
                          <path d="M4.8 8.2 7 10.3 11.2 6" />
                        </Show>
                      </svg>
                      <span class="dlv-tests__text">
                        <span class="dlv-tests__name">
                          <span class="dlv-key">{t.key}</span> {t.title}
                        </span>
                        <Show when={t.commands.length}>
                          <span class="dlv-tests__cmd">{t.commands.join(' && ')}</span>
                        </Show>
                        <Show when={t.summary}>
                          <span class="dlv-tests__sum">{t.summary}</span>
                        </Show>
                      </span>
                      <span class="dlv-tests__result">{t.passed ? 'Passed' : 'Failed'}</span>
                    </li>
                  )}
                </For>
              </ul>
            </Show>
          </section>

          <section class="dlv-card" aria-labelledby="dlv-files-h">
            <div class="dlv-card__head dlv-card__head--plain">
              <h2 id="dlv-files-h" class="dlv-card__title">
                What you got
              </h2>
              <span class="dlv-muted">{plural(r().outputs.length, 'file')} changed</span>
            </div>
            <Show when={outputs().length} fallback={<p class="dlv-empty">Nothing changed on the branch yet.</p>}>
              <div class="dlv-outputs">
                <For each={outputs()}>
                  {(o) => (
                    <div class="dlv-output">
                      <Icon name={o.files > 1 || !o.path.includes('.') ? 'folder' : 'document'} size={16} />
                      <span class="dlv-output__text">
                        <span class="dlv-output__path">{o.path}</span>
                        <span class="dlv-output__desc">{o.desc}</span>
                      </span>
                    </div>
                  )}
                </For>
              </div>
            </Show>
          </section>
        </div>

        <aside class="dlv-aside" aria-label="Cost and timeline">
          <section class="dlv-card" aria-labelledby="dlv-cost-h">
            <div class="dlv-card__head dlv-card__head--plain">
              <h2 id="dlv-cost-h" class="dlv-card__title">
                Cost by employee
              </h2>
              <a class="dlv-link" href={hashHref(ROUTES.costs)}>
                Ledger
              </a>
            </div>
            <Show when={costs().length} fallback={<p class="dlv-empty">Nobody has spent anything yet.</p>}>
              <ol class="dlv-costs">
                <For each={costs()}>
                  {(c) => (
                    <li>
                      <span class="dlv-costs__name">{c.name}</span>
                      <span class="dlv-costs__track" aria-hidden="true">
                        <span style={{ width: `${c.width}%` }} />
                      </span>
                      <span class="dlv-costs__cost">{c.cost}</span>
                    </li>
                  )}
                </For>
              </ol>
            </Show>
          </section>

          <section class="dlv-card" aria-labelledby="dlv-tl-h">
            <h2 id="dlv-tl-h" class="dlv-card__title">
              How it went
            </h2>
            <ol class="dlv-timeline">
              <For each={timeline()}>
                {(t) => (
                  <li data-tone={t.tone}>
                    <span class="dlv-timeline__time">{t.time}</span>
                    <Show when={t.tone === 'gate'} fallback={<span class="dlv-timeline__dot" aria-hidden="true" />}>
                      <svg class="dlv-timeline__gem" width="12" height="12" viewBox="0 0 12 12" aria-hidden="true">
                        <path d="M6 0.8 11.2 6 6 11.2 0.8 6z" />
                      </svg>
                    </Show>
                    <span class="dlv-timeline__text">
                      <strong>{t.title}</strong> <span>{t.desc}</span>
                    </span>
                  </li>
                )}
              </For>
            </ol>
          </section>

          <section class="dlv-card" aria-labelledby="dlv-left-h">
            <h2 id="dlv-left-h" class="dlv-card__title">
              Open questions
            </h2>
            <Show when={r().open_questions.length} fallback={<p class="dlv-muted">Nothing left open. The final handoffs asked no questions.</p>}>
              <For each={r().open_questions}>{(q) => <p class="dlv-question">{q}</p>}</For>
            </Show>
          </section>
        </aside>
      </div>
    </>
  );
}

// ---- Review the diff ---------------------------------------------------------------------------

const ACTION_MARK: Record<DiffFile['action'], { mark: string; label: string }> = {
  CREATED: { mark: 'A', label: 'Added' },
  MODIFIED: { mark: 'M', label: 'Changed' },
  DELETED: { mark: 'D', label: 'Deleted' },
};

function DiffDialog(props: { report: DeliveryReport; onClose: () => void }) {
  const [data, { refetch }] = createResource(
    () => props.report.project.id,
    (id) => query({ type: 'GetIntegrationDiff', project_id: id }, 'IntegrationDiff').then((r) => r.diff),
  );
  const [selected, setSelected] = createSignal<string | null>(null);
  const [filter, setFilter] = createSignal('');
  const counts = createMemo(() => new Map(props.report.outputs.map((o) => [o.path, o])));
  const files = createMemo(() => {
    const q = filter().trim().toLowerCase();
    return (data.latest?.files ?? []).filter((f) => !q || f.path.toLowerCase().includes(q));
  });
  const current = createMemo(() => data.latest?.files.find((f) => f.path === selected()) ?? files()[0] ?? null);
  const branch = () => data.latest?.branch ?? props.report.branch;

  async function copyMerge() {
    const ok = await copyText(mergeCommand(branch()));
    toast(ok ? { text: 'Copied the merge command.' } : { text: mergeCommand(branch()) });
  }

  return (
    <Dialog
      size="editor"
      title="Review the diff"
      subtitle={
        data.latest
          ? `${plural(data.latest.files.length, 'file')} changed on ${data.latest.branch} since ${data.latest.base.slice(0, 7)}`
          : `Changes on ${props.report.branch}`
      }
      onClose={props.onClose}
      bodyClass="dlv-diff"
      footer={
        <>
          <span class="dlv-diff__merge">
            <span class="dlv-muted">Merge it yourself when you are happy with it:</span>
            <code>{mergeCommand(branch())}</code>
            <Button size="sm" variant="ghost" onClick={() => void copyMerge()}>
              Copy
            </Button>
          </span>
          <Button onClick={() => props.onClose()}>Close</Button>
        </>
      }
    >
      <Show
        when={!data.error}
        fallback={
          <Notice tone="error" title="The diff did not load" action={<Button size="sm" onClick={() => void refetch()}>Try again</Button>}>
            {data.error instanceof Error ? data.error.message : String(data.error)}
          </Notice>
        }
      >
        <Show
          when={data.latest}
          fallback={
            <div class="dlv-diff__layout" aria-busy="true">
              <Skeleton height="420px" style={{ flex: '0 0 260px' }} />
              <Skeleton height="420px" style={{ flex: '1 1 auto' }} />
            </div>
          }
        >
          {(d) => (
            <Show when={d().files.length} fallback={<p class="dlv-empty">The branch has no changes yet.</p>}>
              <Show when={d().truncated}>
                <Notice tone="info">More files changed than fit here. Run git diff in the workspace for the rest.</Notice>
              </Show>
              <div class="dlv-diff__layout">
                <nav class="dlv-diff__files" aria-label="Changed files">
                  <Show when={d().files.length > 10}>
                    <SearchInput size="sm" value={filter()} onInput={setFilter} label="Filter files" placeholder="Filter files" />
                  </Show>
                  <ul>
                    <For each={files()}>
                      {(f) => {
                        const c = () => counts().get(f.path);
                        return (
                          <li>
                            <button type="button" aria-current={current()?.path === f.path ? 'true' : undefined} onClick={() => setSelected(f.path)}>
                              <span class="dlv-diff__mark" data-action={f.action} title={ACTION_MARK[f.action].label}>
                                {ACTION_MARK[f.action].mark}
                              </span>
                              <span class="dlv-diff__path">{f.path}</span>
                              <Show when={c()}>
                                {(n) => (
                                  <span class="dlv-diff__counts">
                                    <span class="add">+{n().added}</span> <span class="del">−{n().removed}</span>
                                  </span>
                                )}
                              </Show>
                            </button>
                          </li>
                        );
                      }}
                    </For>
                  </ul>
                </nav>
                <div class="dlv-diff__view">
                  <Show when={current()} keyed>
                    {(f) => <FileDiff file={f} />}
                  </Show>
                </div>
              </div>
            </Show>
          )}
        </Show>
      </Show>
    </Dialog>
  );
}

function FileDiff(props: { file: DiffFile }) {
  const f = props.file;
  const lines = (s: string | null) => (s ? s.split('\n').length : 0);
  return (
    <div class="dlv-diff__file">
      <div class="dlv-diff__filehead">
        <span class="dlv-diff__path">{f.path}</span>
        <span class="dlv-muted">
          {f.binary
            ? 'Binary file'
            : f.action === 'CREATED' || f.old === null
              ? `New file · ${plural(lines(f.new), 'line')}`
              : f.action === 'DELETED' || f.new === null
                ? `Deleted · it had ${plural(lines(f.old), 'line')}`
                : 'Changed'}
        </span>
      </div>
      <Show
        when={!f.binary}
        fallback={<Notice tone="neutral">Binary files are not shown here. Open the workspace to look at it.</Notice>}
      >
        <Show
          when={f.old !== null && f.new !== null}
          fallback={
            <CodeView
              text={f.new ?? f.old ?? ''}
              path={f.path}
              added={f.new !== null}
              maxHeight="560px"
              label={`${f.path}, ${f.new !== null ? 'added' : 'deleted'}`}
            />
          }
        >
          <SideBySideDiff path={f.path} before={f.old!} after={f.new!} />
        </Show>
      </Show>
    </div>
  );
}
