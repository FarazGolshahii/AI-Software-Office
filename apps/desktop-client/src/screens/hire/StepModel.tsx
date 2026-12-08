// Hire step 4 (Hire-Model): tier cards, primary and fallback models, temperature, max tokens,
// the per-task cap and prompt caching, with an `EstimateCost` figure, tier bars and the budget.

import { createEffect, createMemo, createSignal, For, on, onCleanup, Show } from 'solid-js';
import { Field, MoneyInput, parseMoney, Select, TextInput } from '../../components/ui/Field';
import { Meter } from '../../components/ui/Feedback';
import { ChoiceCard, Slider, Switch } from '../../components/ui/Selection';
import { budgetMeterState } from '../../design/status';
import { count, money, moneyPerHour, modelLabel } from '../../lib/format';
import type { CostEstimate } from '../../protocol';
import { office, query } from '../../stores/office';
import type { HireCtx } from './context';
import { localModels, modelOptions, temperatureWord, tierOf, TIERS, turnCostUsd, typicalTurn, type Tier } from './draft';

export default function StepModel(props: { ctx: HireCtx }) {
  const c = props.ctx;
  const d = c.draft;
  const err = (k: string) => c.errors()[k];
  const providers = () => Object.values(office.providers);
  const prices = () => c.settings()?.pricing ?? [];
  const local = createMemo(() => localModels(providers()));
  const tier = createMemo(() => tierOf(d.llm_config.primary_model));

  const options = createMemo(() =>
    modelOptions(prices(), providers(), [d.llm_config.primary_model, d.llm_config.fallback_model]).map((m) => ({
      value: m,
      label: m.startsWith('ollama/') ? `${modelLabel(m)} (on this computer)` : modelLabel(m),
    })),
  );

  const pickTier = (t: Tier) => {
    if (t.id === 'local') {
      const m = local()[0];
      if (!m) return;
      c.setDraft('llm_config', { primary_model: m, fallback_model: null });
      return;
    }
    c.setDraft('llm_config', { primary_model: t.primary, fallback_model: t.fallback });
  };
  const tierModel = (t: Tier) => (t.id === 'local' ? (local()[0] ? modelLabel(local()[0]) : 'Ollama on this computer') : modelLabel(t.primary));

  // Max tokens and the cap are typed as text and committed when they parse.
  const [maxText, setMaxText] = createSignal(String(d.llm_config.max_tokens_per_turn));
  const [capText, setCapText] = createSignal(d.llm_config.task_spend_cap_usd != null ? d.llm_config.task_spend_cap_usd.toFixed(2) : '');
  const [capError, setCapError] = createSignal<string | null>(null);
  const commitMax = (v: string) => {
    setMaxText(v);
    const n = Number(v.replace(/[,\s]/g, ''));
    c.setDraft('llm_config', 'max_tokens_per_turn', Number.isFinite(n) ? Math.round(n) : 0);
  };
  const commitCap = (v: string) => {
    setCapText(v);
    if (!v.trim()) {
      setCapError(null);
      c.setDraft('llm_config', 'task_spend_cap_usd', null);
      return;
    }
    const n = parseMoney(v);
    if (!Number.isFinite(n)) {
      setCapError('Use dollars and cents, like 0.50.');
      return;
    }
    setCapError(null);
    c.setDraft('llm_config', 'task_spend_cap_usd', n);
  };

  // ------------------------------------------------------------------ estimate

  const turn = createMemo(() => typicalTurn(office.ledger));
  const [estimate, setEstimate] = createSignal<CostEstimate | null>(null);
  let timer: ReturnType<typeof setTimeout> | undefined;
  let seq = 0;
  createEffect(
    on(
      () => [d.llm_config.primary_model, d.llm_config.cache_prompts, turn().prompt, turn().completion] as const,
      ([model, cache, prompt, completion]) => {
        if (!model || model === 'ollama/') return;
        clearTimeout(timer);
        const mine = ++seq;
        timer = setTimeout(() => {
          query({ type: 'EstimateCost', model_id: model, prompt_tokens: prompt, completion_tokens: completion, cache_prompts: cache }, 'CostEstimate')
            .then((r) => mine === seq && setEstimate(r.estimate))
            .catch(() => mine === seq && setEstimate(null));
        }, 250);
      },
    ),
  );
  onCleanup(() => clearTimeout(timer));

  const bars = createMemo(() => {
    const t = turn();
    const costs = TIERS.map((x) => {
      if (x.id === 'local') return 0;
      return turnCostUsd(
        prices().find((p) => p.model_id === x.primary),
        t.prompt,
        t.completion,
        d.llm_config.cache_prompts,
      );
    });
    const max = Math.max(...costs.map((v) => v ?? 0), 0.000001);
    return TIERS.map((x, i) => ({ tier: x, cost: costs[i], share: costs[i] == null ? 0 : Math.max(0.02, (costs[i] as number) / max) }));
  });

  // ------------------------------------------------------------------ budget

  const budget = () => office.budget;
  const left = () => (budget() ? Math.max(0, budget()!.limit_usd - budget()!.spent_usd) : null);

  return (
    <div class="hire-grid">
      <div class="hire-main" style={{ gap: '16px' }}>
        <fieldset class="hire-fieldset">
          <legend>Intelligence tier</legend>
          <div class="tier-grid">
            <For each={TIERS}>
              {(t) => (
                <ChoiceCard
                  name="tier"
                  value={t.id}
                  checked={tier() === t.id}
                  disabled={t.id === 'local' && !local().length}
                  onSelect={() => pickTier(t)}
                  title={
                    <span class="row row--between" style={{ 'align-items': 'baseline', gap: '8px' }}>
                      <span>{t.name}</span>
                      <span class="tier-cost">{t.cost}</span>
                    </span>
                  }
                  description={
                    <>
                      <span class="tier-model">{tierModel(t)}</span>
                      <span>{t.id === 'local' && !local().length ? 'No local models found. Start Ollama, then test it in Settings.' : t.desc}</span>
                    </>
                  }
                />
              )}
            </For>
          </div>
        </fieldset>

        <div class="hire-fields">
          <Field label="Primary model" id="m-primary" error={err('primary')}>
            {(f) => (
              <Select
                id={f.id}
                options={options()}
                value={d.llm_config.primary_model}
                invalid={f.invalid}
                aria-describedby={f.describedBy}
                onChange={(v) => c.setDraft('llm_config', 'primary_model', v)}
              />
            )}
          </Field>
          <Field label="Fallback model" id="m-fallback">
            {(f) => (
              <Select
                id={f.id}
                options={[{ value: '', label: 'No fallback' }, ...options().filter((o) => o.value !== d.llm_config.primary_model)]}
                value={d.llm_config.fallback_model ?? ''}
                onChange={(v) => c.setDraft('llm_config', 'fallback_model', v || null)}
              />
            )}
          </Field>
          <p class="hire-note hire-fields__full">
            If the provider rate-limits or stalls, {c.who()} retries after 1, 2 and 4 seconds, then moves to the fallback. The task state is kept and Sam
            is told.
          </p>
          <div class="field">
            <div class="row row--between">
              <label for="m-temp" class="field__label">
                Temperature
              </label>
              <output for="m-temp" class="hire-mono-muted">
                {d.llm_config.temperature.toFixed(1)} · {temperatureWord(d.llm_config.temperature)}
              </output>
            </div>
            <Slider
              id="m-temp"
              min={0}
              max={1}
              step={0.1}
              value={Math.min(1, d.llm_config.temperature)}
              label="Temperature"
              valueText={`${d.llm_config.temperature.toFixed(1)}, ${temperatureWord(d.llm_config.temperature)}`}
              onInput={(v) => c.setDraft('llm_config', 'temperature', Math.round(v * 10) / 10)}
            />
          </div>
          <Field label="Max tokens per turn" id="m-max" error={err('max_tokens')}>
            {(f) => (
              <TextInput
                id={f.id}
                mono
                inputmode="numeric"
                value={maxText()}
                invalid={f.invalid}
                aria-describedby={f.describedBy}
                onInput={(e) => commitMax(e.currentTarget.value)}
              />
            )}
          </Field>
          <Field label="Spend cap per task" id="m-cap" error={capError() ?? err('cap')} hint="Pauses and asks you before one task costs more. Empty means no cap.">
            {(f) => (
              <MoneyInput id={f.id} value={capText()} placeholder="No cap" invalid={f.invalid} describedBy={f.describedBy} onInput={commitCap} />
            )}
          </Field>
          <div class="cache-row">
            <Switch checked={d.llm_config.cache_prompts} labelledBy="m-cache" describedBy="m-cache-d" onChange={(v) => c.setDraft('llm_config', 'cache_prompts', v)} />
            <span class="col">
              <span id="m-cache" class="switch-row__title">
                Cache repeated context
              </span>
              <span id="m-cache-d" class="switch-row__desc">
                Envelope, prompt and pinned docs are billed at the cached rate where the provider supports it.
              </span>
            </span>
          </div>
        </div>
      </div>

      <aside class="hire-aside">
        <section class="hire-card" aria-labelledby="est-h">
          <h3 id="est-h" class="overline" style={{ margin: 0 }}>
            Estimated cost per task
          </h3>
          <span class="hire-figure">
            <Show when={estimate()} fallback={d.llm_config.primary_model.startsWith('ollama/') ? '$0.00' : '…'}>
              {(e) => (e().per_task_high_usd < 0.01 ? 'under $0.01' : `${money(e().per_task_low_usd)}–${money(e().per_task_high_usd)}`)}
            </Show>
          </span>
          <span class="hire-aside__text">
            {turn().fromProject
              ? `From this project’s turns so far (about ${count(turn().prompt)} prompt and ${count(turn().completion)} output tokens a turn).`
              : `From typical turn sizes (${count(turn().prompt)} prompt, ${count(turn().completion)} output tokens). Sam corrects it after the first turns.`}
            <Show when={estimate()?.assumptions.includes('not in the pricing table')}> This model is not in the pricing table, so a conservative price is used.</Show>
          </span>
          <div class="tier-bars" role="img" aria-label={`Relative cost of each tier: ${bars().map((b) => `${b.tier.name} ${b.cost == null ? 'unknown' : money(b.cost)} a turn`).join(', ')}`}>
            <For each={bars()}>
              {(b) => (
                <span class="tier-bar" data-current={tier() === b.tier.id ? 'true' : undefined}>
                  <span>{b.tier.name}</span>
                  <span class="tier-bar__track">
                    <span style={{ width: `${Math.round(b.share * 100)}%` }} />
                  </span>
                </span>
              )}
            </For>
          </div>
        </section>
        <section class="hire-card" aria-labelledby="bud-h">
          <h3 id="bud-h" class="overline" style={{ margin: 0 }}>
            Project budget
          </h3>
          <Show when={budget()} fallback={<span class="hire-aside__text">No budget yet. Start a project to set one.</span>}>
            {(b) => (
              <>
                <span style={{ 'font-size': '13px' }}>
                  <strong class="num-mono">{money(left())}</strong> left of {money(b().limit_usd)}
                  {b().burn_per_hour_usd > 0 ? ` · burning ${moneyPerHour(b().burn_per_hour_usd)}` : ''}
                </span>
                <Meter
                  value={b().limit_usd > 0 ? b().spent_usd / b().limit_usd : 0}
                  tone={budgetMeterState(b().spent_usd, b().limit_usd, b().warn_fraction)}
                  label={`${Math.round((b().limit_usd > 0 ? b().spent_usd / b().limit_usd : 0) * 100)} percent of the budget used`}
                />
              </>
            )}
          </Show>
          <span class="hire-note">{c.who()} stays idle until work arrives, so hiring costs nothing by itself.</span>
        </section>
      </aside>
    </div>
  );
}
