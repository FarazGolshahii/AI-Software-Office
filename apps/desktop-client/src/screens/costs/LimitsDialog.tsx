// Circuit breakers ("Edit limits" on the Costs page): the project cap, the daily cap, where Sam
// warns, when a rework loop stops and each person's per-task cap. Every limit is saved by the
// command that owns it, and only what changed is sent.

import { createEffect, createMemo, createSignal, For, on, Show } from 'solid-js';
import { AgentAvatar } from '../../components/product/Agent';
import { useOverlays } from '../../components/shell/nav';
import { Button, LinkButton } from '../../components/ui/Button';
import { Notice } from '../../components/ui/Feedback';
import { Field, MoneyInput, parseMoney } from '../../components/ui/Field';
import { Dialog } from '../../components/ui/Overlay';
import { Slider, Stepper, Switch } from '../../components/ui/Selection';
import { listJoin, money, plural } from '../../lib/format';
import type { Agent } from '../../protocol';
import { latestBlueprint } from '../../stores/catalog';
import { office, request } from '../../stores/office';
import { agentsInOrder, budgetGauge, isScrumMaster } from '../../stores/selectors';
import { toast, toastError } from '../../stores/ui';
import './costs.css';

const WARN_MIN = 50;
const WARN_MAX = 95;
const REWORK_MIN = 1;
const REWORK_MAX = 10;

interface CapRow {
  agent: Agent;
  cap: number | null;
}

/** "5" → "5.00"; keeps what the person typed when it does not parse. */
function moneyText(n: number | null | undefined): string {
  return n === null || n === undefined || !Number.isFinite(n) ? '' : n.toFixed(2);
}

export default function LimitsDialog() {
  const overlays = useOverlays();
  return (
    <Show
      when={office.project}
      fallback={
        <Dialog title="No project yet" size="small" onClose={() => overlays.closeDialog()} footer={<Button onClick={() => overlays.closeDialog()}>Close</Button>}>
          <p style={{ margin: 0 }}>Limits belong to a project. Start one on your desk first.</p>
        </Dialog>
      }
    >
      <LimitsBody />
    </Show>
  );
}

function LimitsBody() {
  const overlays = useOverlays();
  const gauge = createMemo(() => budgetGauge(office));
  const spent = () => gauge().spent;
  const settings = () => office.settings;

  // The form starts from what the daemon holds now.
  const startCap = gauge().limit;
  const startDaily = settings()?.budget_daily_usd ?? office.budget?.daily_cap_usd ?? null;
  const startWarn = Math.round((settings()?.warn_fraction ?? office.budget?.warn_fraction ?? 0.8) * 100);
  const startRework = settings()?.max_rework_cycles ?? 3;

  const [cap, setCap] = createSignal(moneyText(startCap));
  const [dailyOn, setDailyOn] = createSignal(startDaily !== null);
  const [daily, setDaily] = createSignal(moneyText(startDaily ?? Math.max(1, Math.ceil(startCap / 2))));
  const [warn, setWarn] = createSignal(Math.min(WARN_MAX, Math.max(WARN_MIN, Math.round(startWarn / 5) * 5)));
  const [rework, setRework] = createSignal(Math.min(REWORK_MAX, Math.max(REWORK_MIN, startRework)));
  const [busy, setBusy] = createSignal(false);
  const [tried, setTried] = createSignal(false);

  const capValue = () => parseMoney(cap());
  const dailyValue = () => parseMoney(daily());
  const capError = createMemo(() => {
    const c = capValue();
    if (!cap().trim()) return 'Enter the project cap.';
    if (!Number.isFinite(c) || c <= 0) return 'Use dollars and cents, like 8.00.';
    if (c !== startCap && c <= spent()) return `The cap must be above the ${money(spent())} already spent. To stop now, use Pause everyone.`;
    return null;
  });
  const dailyError = createMemo(() => {
    if (!dailyOn()) return null;
    const d = dailyValue();
    if (!daily().trim()) return 'Enter the daily cap, or turn it off.';
    if (!Number.isFinite(d) || d <= 0) return 'Use dollars and cents, like 2.00.';
    return null;
  });

  const capChanged = () => Number.isFinite(capValue()) && Math.abs(capValue() - startCap) > 0.0001;
  const dailyNow = () => (dailyOn() ? dailyValue() : null);
  const dailyChanged = () => {
    const d = dailyNow();
    return d === null ? startDaily !== null : startDaily === null || Math.abs(d - startDaily) > 0.0001;
  };
  const warnChanged = () => warn() !== startWarn;
  const reworkChanged = () => rework() !== startRework;
  const changed = () => capChanged() || dailyChanged() || warnChanged() || reworkChanged();

  const warnAtMoney = () => {
    const c = Number.isFinite(capValue()) ? capValue() : startCap;
    return (c * warn()) / 100;
  };

  // Per-task caps live on each blueprint's model settings; they are edited on the Model step.
  const [caps, setCaps] = createSignal<CapRow[] | null>(null);
  const capKey = createMemo(() => agentsInOrder(office).map((a) => `${a.id}@${a.current_rev}`).join('|'));
  createEffect(
    on(capKey, () => {
      const people = agentsInOrder(office).filter((a) => !isScrumMaster(a));
      Promise.all(
        people.map(async (a) => {
          try {
            return { agent: a, cap: (await latestBlueprint(a.id)).blueprint.llm_config.task_spend_cap_usd } as CapRow;
          } catch {
            return { agent: a, cap: null } as CapRow;
          }
        }),
      ).then(setCaps);
    }),
  );
  const capped = () => (caps() ?? []).filter((r) => r.cap !== null && r.cap > 0);

  const close = () => overlays.closeDialog();

  async function save() {
    setTried(true);
    const p = office.project;
    if (!p || capError() || dailyError()) return;
    if (!changed()) {
      close();
      return;
    }
    setBusy(true);
    const done: string[] = [];
    try {
      if (capChanged()) {
        await request({ type: 'UpdateBudgetLimit', project_id: p.id, new_limit_usd: capValue(), resume_all: false, warn_again: true });
        done.push(`the cap to ${money(capValue())}`);
      }
      if (dailyChanged()) {
        await request({ type: 'SetDailyCap', project_id: p.id, daily_cap_usd: dailyNow() });
        done.push(dailyNow() === null ? 'the daily cap off' : `the daily cap to ${money(dailyNow()!)}`);
      }
      if (warnChanged() || reworkChanged()) {
        await request({
          type: 'UpdateSettings',
          project: {
            project_id: p.id,
            warn_fraction: warnChanged() ? warn() / 100 : null,
            max_rework_cycles: reworkChanged() ? rework() : null,
          },
        });
        if (warnChanged()) done.push(`the warning to ${warn()}%`);
        if (reworkChanged()) done.push(`the rework stop to ${plural(rework(), 'round')}`);
      }
      toast({ text: `Set ${listJoin(done)}.`, tone: 'success' });
      close();
    } catch (e) {
      toastError(e, done.length ? `Set ${listJoin(done)}, then failed` : 'Could not save the limits');
    } finally {
      setBusy(false);
    }
  }

  return (
    <Dialog
      title="Limits"
      subtitle="Circuit breakers stop spending before it surprises you. A paused agent finishes its current step and keeps its context."
      size="confirm"
      onClose={close}
      bodyStyle={{ display: 'flex', 'flex-direction': 'column', gap: '18px' }}
      footer={
        <>
          <span class="grow" />
          <Button onClick={close}>Cancel</Button>
          <Button variant="primary" busy={busy()} disabled={tried() && (!!capError() || !!dailyError())} onClick={() => void save()}>
            Save limits
          </Button>
        </>
      }
    >
      <div class="limits-grid">
        <Field label="Project cap" id="lim-cap" error={tried() && capError()} hint={`Everyone pauses at the cap. ${money(spent())} spent so far.`}>
          {(f) => (
            <MoneyInput id={f.id} value={cap()} invalid={f.invalid} describedBy={f.describedBy} onInput={setCap} onKeyDown={(e) => e.key === 'Enter' && void save()} />
          )}
        </Field>

        <div class="field">
          <div class="limits-row">
            <span id="lim-daily-label" class="field__label" style={{ margin: 0 }}>
              Daily cap
            </span>
            <Switch checked={dailyOn()} onChange={setDailyOn} labelledBy="lim-daily-label" describedBy="lim-daily-hint" />
          </div>
          <Show
            when={dailyOn()}
            fallback={
              <span id="lim-daily-hint" class="field__hint">
                Off. Only the project cap applies. {money(office.budget?.spent_today_usd ?? 0)} spent today.
              </span>
            }
          >
            <MoneyInput
              id="lim-daily"
              label="Daily cap"
              value={daily()}
              invalid={tried() && !!dailyError()}
              describedBy="lim-daily-hint"
              suffix="a day"
              onInput={setDaily}
              onKeyDown={(e) => e.key === 'Enter' && void save()}
            />
            <Show
              when={tried() && dailyError()}
              fallback={
                <span id="lim-daily-hint" class="field__hint">
                  Everyone pauses for the rest of the day at this amount. {money(office.budget?.spent_today_usd ?? 0)} spent today.
                </span>
              }
            >
              <span id="lim-daily-hint" class="field__error" role="alert">
                {dailyError()}
              </span>
            </Show>
          </Show>
        </div>

        <div class="field">
          <div class="limits-row">
            <label for="lim-warn" class="field__label" style={{ margin: 0 }}>
              Warn me at
            </label>
            <span class="num-mono" aria-hidden="true">
              {warn()}% · {money(warnAtMoney())}
            </span>
          </div>
          <Slider
            id="lim-warn"
            min={WARN_MIN}
            max={WARN_MAX}
            step={5}
            value={warn()}
            label="Warn me at"
            valueText={`${warn()} percent, ${money(warnAtMoney())}`}
            onInput={setWarn}
          />
          <span class="field__hint">Sam raises a soft-cap alert here. Nobody pauses until the cap.</span>
        </div>

        <div class="field">
          <div class="limits-row">
            <span id="lim-rework-label" class="field__label" style={{ margin: 0 }}>
              Stop a rework loop after
            </span>
            <Stepper value={rework()} min={REWORK_MIN} max={REWORK_MAX} label="Rework rounds" onChange={setRework} />
          </div>
          <span class="field__hint">
            After {plural(rework(), 'round')} of the same task going back and forth, the loop stops and comes to you.
          </span>
        </div>
      </div>

      <section class="col" style={{ gap: '8px' }} aria-labelledby="lim-task-h">
        <div class="row" style={{ 'justify-content': 'space-between', gap: '8px' }}>
          <h3 id="lim-task-h" class="cap-overline">
            Per-task caps
          </h3>
          <span class="costs-muted" style={{ 'font-size': '12px' }}>
            Set on each person's Model step
          </span>
        </div>
        <Show when={caps()} fallback={<p class="costs-note">Reading each person's model settings…</p>}>
          <Show
            when={(caps() ?? []).length}
            fallback={<p class="costs-note">Nobody is hired yet. Per-task caps come with each new hire.</p>}
          >
            <ul class="limits-caps">
              <For each={caps()!}>
                {(r) => (
                  <li>
                    <span class="row" style={{ gap: '8px', 'min-width': 0 }}>
                      <AgentAvatar name={r.agent.name} tint={r.agent.avatar_tint} size={24} />
                      <span>
                        <strong>{r.agent.name}</strong> <span class="costs-muted">{r.agent.title}</span>
                      </span>
                    </span>
                    <span class="row" style={{ gap: '10px' }}>
                      <span class="num-mono">{r.cap !== null && r.cap > 0 ? `${money(r.cap)} a task` : 'No cap'}</span>
                      <LinkButton
                        aria-label={`${r.cap ? 'Change' : 'Set'} ${r.agent.name}'s per-task cap`}
                        onClick={() => overlays.openDialog('hire', { edit: r.agent.id, step: '4' })}
                      >
                        {r.cap ? 'Change' : 'Set'}
                      </LinkButton>
                    </span>
                  </li>
                )}
              </For>
            </ul>
            <Show when={!capped().length}>
              <span class="field__hint">Nobody has a per-task cap. A task can spend up to the project cap.</span>
            </Show>
          </Show>
        </Show>
      </section>

      <Show when={gauge().state === 'FROZEN'}>
        <Notice tone="warning" icon="pause" title="Everyone is paused at the cap">
          Raising the cap here keeps them paused. To raise it and resume in one step, use Raise the cap.
        </Notice>
      </Show>
    </Dialog>
  );
}
