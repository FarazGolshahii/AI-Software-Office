// Budget cap (plan P2.17, Budget-Frozen artboard). Opens by itself when the cap freezes the
// office and from "Raise the cap": what is on hold and where each task stopped, raise options
// with Sam's projection, resume and warn-again choices, and where the money went. The button
// says exactly what it will do and sends `UpdateBudgetLimit`.

import { createMemo, createSignal, For, Show } from 'solid-js';
import { AgentAvatar } from '../../components/product/Agent';
import { ROUTES, useOverlays } from '../../components/shell/nav';
import { Button, IconButton, LinkButton } from '../../components/ui/Button';
import { MoneyInput, parseMoney } from '../../components/ui/Field';
import { Dialog } from '../../components/ui/Overlay';
import { Icon } from '../../design/Icon';
import { clock, money, percent, plural } from '../../lib/format';
import { office, request } from '../../stores/office';
import { agentsInOrder, budgetGauge } from '../../stores/selectors';
import { toast, toastError } from '../../stores/ui';
import { agentRows, capOptions, heldTasks, spendSummary, type CapOption } from './model';
import './costs.css';

const HELD_SHOWN = 6;

export default function CapDialog() {
  const overlays = useOverlays();
  return (
    <Show when={office.project} fallback={<NoProjectCap onClose={() => overlays.closeDialog()} />}>
      <CapDialogBody />
    </Show>
  );
}

function NoProjectCap(props: { onClose: () => void }) {
  return (
    <Dialog title="No project yet" size="small" onClose={props.onClose} footer={<Button onClick={props.onClose}>Close</Button>}>
      <p style={{ margin: 0 }}>Start a project on your desk first. Its budget cap lives there.</p>
    </Dialog>
  );
}

function CapDialogBody() {
  const overlays = useOverlays();
  const gauge = createMemo(() => budgetGauge(office));
  const frozen = () => gauge().state === 'FROZEN';
  const spent = () => gauge().spent;
  const limit = () => gauge().limit;
  const options = createMemo(() => capOptions(spent(), limit(), office.budget?.projection ?? null));
  const [pick, setPick] = createSignal<CapOption['id']>('fit');
  const [custom, setCustom] = createSignal('');
  const [resume, setResume] = createSignal(true);
  const [warnAgain, setWarnAgain] = createSignal(true);
  const [busy, setBusy] = createSignal(false);
  const [tried, setTried] = createSignal(false);

  const cap = createMemo(() => (pick() === 'custom' ? parseMoney(custom()) : (options().find((o) => o.id === pick())?.cap ?? NaN)));
  const capError = createMemo(() => {
    const c = cap();
    if (pick() === 'custom' && !custom().trim()) return 'Enter the new cap.';
    if (!Number.isFinite(c) || c <= 0) return 'Use dollars and cents, like 8.00.';
    if (c <= spent()) return `The new cap must be above the ${money(spent())} already spent.`;
    return null;
  });
  const cta = () => {
    const c = cap();
    const valid = !capError();
    const tail = frozen() && resume() ? ' and resume' : '';
    return valid ? `Raise to ${money(c)}${tail}` : `Raise${tail}`;
  };
  const warnShare = () => office.budget?.warn_fraction ?? office.settings?.warn_fraction ?? 0.8;

  const held = createMemo(() => (frozen() ? heldTasks(office) : []));
  // When the cap stopped everyone: the time of the office's cap alert.
  const cappedAt = createMemo(() =>
    frozen() ? Object.values(office.alerts).find((a) => a.alert_type === 'BUDGET_CAP' && a.status === 'OPEN')?.created_at ?? null : null,
  );
  const spend = createMemo(() => spendSummary(agentRows(office.budget ?? null, agentsInOrder(office))));
  const close = () => overlays.closeDialog();

  async function submit() {
    setTried(true);
    const p = office.project;
    if (!p || capError()) return;
    const c = cap();
    setBusy(true);
    try {
      await request({ type: 'UpdateBudgetLimit', project_id: p.id, new_limit_usd: c, resume_all: frozen() && resume(), warn_again: warnAgain() });
      toast({ text: `Cap raised to ${money(c)}.${frozen() && resume() ? ' Everyone is back at work.' : ''}`, tone: 'success' });
      close();
    } catch (e) {
      toastError(e, 'Could not raise the cap');
    } finally {
      setBusy(false);
    }
  }

  return (
    <Dialog
      title={frozen() ? 'Budget cap reached' : 'Raise the budget cap'}
      size="confirm"
      onClose={close}
      bodyClass="cap-body"
      bodyStyle={{ padding: '16px 22px' }}
      head={
        <div class="cap-head">
          <span class="cap-head__icon" data-tone={frozen() ? undefined : 'decision'} aria-hidden="true">
            <Icon name={frozen() ? 'pause' : 'budget'} size={20} />
          </span>
          <div class="cap-head__text">
            <h2>{frozen() ? 'Budget cap reached' : 'Raise the budget cap'}</h2>
            <p>
              {money(spent())} of {money(limit())} spent{cappedAt() ? ` at ${clock(cappedAt())}` : ''}.{' '}
              {frozen()
                ? 'Every agent stopped at its next step boundary, kept its context and is costing nothing.'
                : `A higher cap lets the team keep working past ${money(limit())}. Nobody pauses until they reach it.`}
            </p>
          </div>
          <IconButton icon="close" label={frozen() ? 'Close and keep everyone paused' : 'Close'} onClick={close} iconSize={20} />
        </div>
      }
      footer={
        <>
          <LinkButton
            onClick={() => {
              overlays.go(ROUTES.costs);
            }}
          >
            Review spend
          </LinkButton>
          <span class="grow" />
          <Button onClick={close}>{frozen() ? 'Keep paused' : 'Cancel'}</Button>
          <Button variant="decision" icon={frozen() && resume() ? 'play' : undefined} busy={busy()} disabled={tried() && !!capError()} onClick={() => void submit()}>
            {cta()}
          </Button>
        </>
      }
    >
      <Show when={frozen()}>
        <section class="col" style={{ gap: '8px' }} aria-labelledby="hold-h">
          <h3 id="hold-h" class="cap-overline">
            On hold · {plural(held().length, 'task')}
          </h3>
          <Show when={held().length} fallback={<p class="costs-note">No task was in progress. Nothing is lost.</p>}>
            <ul class="cap-held">
              <For each={held().slice(0, HELD_SHOWN)}>
                {(h) => (
                  <li>
                    <Show when={h.agent} fallback={<span style={{ width: '30px' }} />}>
                      {(a) => <AgentAvatar name={a().name} tint={a().avatar_tint} state="paused" size={30} />}
                    </Show>
                    <span class="cap-held__text">
                      <span>
                        <strong>{h.agent?.name ?? 'Unassigned'}</strong> <span class="costs-key">{h.task.key}</span> {h.task.title}
                      </span>
                      <span class="cap-held__where">{h.where}</span>
                    </span>
                  </li>
                )}
              </For>
              <Show when={held().length > HELD_SHOWN}>
                <li class="cap-held__where">And {plural(held().length - HELD_SHOWN, 'more task')}, all kept as they were.</li>
              </Show>
            </ul>
          </Show>
        </section>
      </Show>

      <fieldset class="col" style={{ gap: '8px', margin: 0, padding: 0, border: 0 }}>
        <legend class="cap-overline" style={{ padding: 0, 'margin-bottom': '8px' }}>
          Raise the cap
        </legend>
        <div class="cap-options">
          <For each={options()}>
            {(o) => (
              <label class="cap-option" data-on={pick() === o.id ? 'true' : undefined}>
                <input type="radio" name="raise" checked={pick() === o.id} onChange={() => setPick(o.id)} />
                <span class="col" style={{ gap: '2px' }}>
                  <span class="cap-option__label">{o.label}</span>
                  <span class="cap-option__desc">{o.desc}</span>
                </span>
              </label>
            )}
          </For>
        </div>
        <Show when={pick() === 'custom'}>
          <div class="col" style={{ gap: '4px' }}>
            <span class="row" style={{ gap: '8px' }}>
              <label for="cap-custom" style={{ 'font-size': '13px', 'font-weight': 600 }}>
                New cap
              </label>
              <MoneyInput
                id="cap-custom"
                value={custom()}
                placeholder={(Math.ceil(spent() + 1)).toFixed(2)}
                invalid={tried() && !!capError()}
                describedBy={tried() && capError() ? 'cap-custom-err' : undefined}
                onInput={setCustom}
                onKeyDown={(e) => e.key === 'Enter' && void submit()}
              />
            </span>
            <Show when={tried() && capError()}>
              <span id="cap-custom-err" class="field__error" role="alert">
                {capError()}
              </span>
            </Show>
          </div>
        </Show>
        <Show when={pick() !== 'custom' && tried() && capError()}>
          <span class="field__error" role="alert">
            {capError()}
          </span>
        </Show>
        <Show when={frozen()}>
          <label class="cap-check">
            <input type="checkbox" checked={resume()} onChange={(e) => setResume(e.currentTarget.checked)} />
            Resume every agent as soon as the cap is raised
          </label>
        </Show>
        <label class="cap-check">
          <input type="checkbox" checked={warnAgain()} onChange={(e) => setWarnAgain(e.currentTarget.checked)} />
          Warn me again at {percent(warnShare())} of the new cap
        </label>
      </fieldset>

      <Show when={spend().length}>
        <section class="col" style={{ gap: '8px' }} aria-labelledby="where-h">
          <h3 id="where-h" class="cap-overline">
            Where the {money(spent())} went
          </h3>
          <ol class="cap-spend">
            <For each={spend()}>
              {(s) => (
                <li data-rest={s.id === 'others' ? 'true' : undefined}>
                  <span class="costs-bars__who">
                    <strong>{s.name}</strong> <span>{s.role}</span>
                  </span>
                  <span class="costs-bar" aria-hidden="true">
                    <span style={{ width: `${(s.share * 100).toFixed(1)}%` }} />
                  </span>
                  <span class="costs-num">{money(s.cost)}</span>
                </li>
              )}
            </For>
          </ol>
        </section>
      </Show>
    </Dialog>
  );
}
