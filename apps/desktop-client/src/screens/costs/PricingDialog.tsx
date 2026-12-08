// Model pricing (Settings → "Edit pricing", plan P2.17/P2.18): the table Sam prices every call
// with, in dollars per million tokens. Seed prices ship with the app; any row you change becomes
// yours. Only changed and added rows are sent (`UpdatePricing`), so untouched seed rows stay seed.

import { createEffect, createMemo, createSignal, For, on, Show } from 'solid-js';
import { createStore, produce } from 'solid-js/store';
import { useOverlays } from '../../components/shell/nav';
import { Button, IconButton } from '../../components/ui/Button';
import { Notice, Skeleton } from '../../components/ui/Feedback';
import { SearchInput } from '../../components/ui/Field';
import { Dialog } from '../../components/ui/Overlay';
import { ago, plural, PROVIDER_LABEL } from '../../lib/format';
import type { ModelPrice, ProviderKind } from '../../protocol';
import { patchSettings, useSettings } from '../../stores/catalog';
import { now, office, request } from '../../stores/office';
import { toast, toastError } from '../../stores/ui';
import { parsePrice, priceText } from './model';
import './costs.css';

const PROVIDERS = Object.keys(PROVIDER_LABEL) as ProviderKind[];

interface Draft {
  key: string;
  model_id: string;
  provider_kind: ProviderKind;
  input: string;
  cached: string;
  output: string;
  source: ModelPrice['source'];
  updated_at: number;
  added: boolean;
  original: ModelPrice | null;
}

function draftOf(p: ModelPrice): Draft {
  return {
    key: p.model_id,
    model_id: p.model_id,
    provider_kind: p.provider_kind,
    input: priceText(p.input_per_mtok),
    cached: priceText(p.cached_input_per_mtok),
    output: priceText(p.output_per_mtok),
    source: p.source,
    updated_at: p.updated_at,
    added: false,
    original: p,
  };
}

type PriceField = 'input' | 'cached' | 'output';
const FIELDS: { key: PriceField; label: string }[] = [
  { key: 'input', label: 'Input' },
  { key: 'cached', label: 'Cached input' },
  { key: 'output', label: 'Output' },
];

function fieldError(d: Draft, f: PriceField): string | null {
  const v = parsePrice(d[f]);
  return Number.isFinite(v) ? null : `${FIELDS.find((x) => x.key === f)!.label} needs a price like 3.00`;
}

function isChanged(d: Draft): boolean {
  if (d.added) return true;
  const o = d.original!;
  const same = (a: string, b: number) => Math.abs(parsePrice(a) - b) < 1e-9;
  return !(same(d.input, o.input_per_mtok) && same(d.cached, o.cached_input_per_mtok) && same(d.output, o.output_per_mtok));
}

export default function PricingDialog() {
  const overlays = useOverlays();
  const bundle = useSettings();
  const [rows, setRows] = createStore<Draft[]>([]);
  const [ready, setReady] = createSignal(false);
  const [filter, setFilter] = createSignal('');
  const [busy, setBusy] = createSignal(false);
  const [tried, setTried] = createSignal(false);
  let seq = 0;

  // Fill the form once, when the bundle arrives; later pushes do not overwrite edits.
  createEffect(
    on(bundle.data, (b) => {
      if (!b || ready()) return;
      setRows(b.pricing.map(draftOf));
      setReady(true);
    }),
  );

  const inUse = createMemo(() => new Set((office.budget?.model_breakdown ?? []).filter((m) => m.spent_usd > 0).map((m) => m.model_id)));
  const shown = createMemo(() => {
    const q = filter().trim().toLowerCase();
    const list = rows
      .map((r, i) => ({ r, i }))
      .filter(({ r }) => !q || r.added || r.model_id.toLowerCase().includes(q) || PROVIDER_LABEL[r.provider_kind].toLowerCase().includes(q));
    return list.sort((a, b) => {
      if (a.r.added !== b.r.added) return a.r.added ? 1 : -1;
      const ua = inUse().has(a.r.model_id) ? 0 : 1;
      const ub = inUse().has(b.r.model_id) ? 0 : 1;
      return ua - ub || a.r.model_id.localeCompare(b.r.model_id);
    });
  });
  const changed = createMemo(() => rows.filter(isChanged));

  const idError = (d: Draft): string | null => {
    if (!d.added) return null;
    const id = d.model_id.trim();
    if (!id) return 'Name the model, like anthropic/claude-sonnet-5-5';
    if (/\s/.test(id)) return 'A model id has no spaces';
    const dupes = rows.filter((x) => x.model_id.trim() === id).length;
    return dupes > 1 ? 'This model is already in the table' : null;
  };
  const errors = createMemo(() => {
    const out: string[] = [];
    for (const d of changed()) {
      const e = idError(d) ?? fieldError(d, 'input') ?? fieldError(d, 'cached') ?? fieldError(d, 'output');
      if (e) out.push(`${d.model_id.trim() || 'New model'}: ${e}`);
    }
    return out;
  });

  function addRow() {
    seq += 1;
    setRows(
      produce((list) => {
        list.push({
          key: `new:${seq}`,
          model_id: '',
          provider_kind: 'OPENROUTER',
          input: '',
          cached: '',
          output: '',
          source: 'USER',
          updated_at: 0,
          added: true,
          original: null,
        });
      }),
    );
    setFilter('');
    queueMicrotask(() => document.getElementById(`price-id-new:${seq}`)?.focus());
  }

  function removeRow(key: string) {
    setRows((list) => list.filter((r) => r.key !== key));
  }

  function resetRow(i: number) {
    const o = rows[i].original;
    if (!o) return;
    setRows(i, draftOf(o));
  }

  const close = () => overlays.closeDialog();

  async function save() {
    setTried(true);
    if (errors().length) return;
    const list = changed();
    if (!list.length) {
      close();
      return;
    }
    const prices: ModelPrice[] = list.map((d) => ({
      model_id: d.model_id.trim(),
      provider_kind: d.provider_kind,
      input_per_mtok: parsePrice(d.input),
      cached_input_per_mtok: parsePrice(d.cached),
      output_per_mtok: parsePrice(d.output),
      updated_at: 0,
      source: 'USER',
    }));
    setBusy(true);
    try {
      await request({ type: 'UpdatePricing', prices });
      const at = now();
      patchSettings((s) => {
        const next = [...s.pricing];
        for (const p of prices) {
          const row = { ...p, updated_at: at };
          const i = next.findIndex((x) => x.model_id === p.model_id);
          if (i >= 0) next[i] = row;
          else next.push(row);
        }
        return { ...s, pricing: next };
      });
      toast({ text: `Saved prices for ${plural(prices.length, 'model')}. New calls use them; past calls keep what they cost.`, tone: 'success' });
      close();
    } catch (e) {
      toastError(e, 'Could not save the prices');
    } finally {
      setBusy(false);
    }
  }

  return (
    <Dialog
      title="Model pricing"
      subtitle="Dollars per million tokens. Sam prices every call with this table; the ledger keeps what each past call cost."
      size="briefing"
      onClose={close}
      bodyStyle={{ display: 'flex', 'flex-direction': 'column', gap: '12px' }}
      footer={
        <>
          <Button icon="hire" variant="ghost" onClick={addRow} disabled={!ready()}>
            Add a model
          </Button>
          <span class="grow" />
          <span class="costs-muted" style={{ 'font-size': '12.5px' }} aria-live="polite">
            {changed().length ? `${plural(changed().length, 'change')} to save` : ''}
          </span>
          <Button onClick={close}>Cancel</Button>
          <Button variant="primary" busy={busy()} disabled={!ready() || (tried() && errors().length > 0)} onClick={() => void save()}>
            Save prices
          </Button>
        </>
      }
    >
      <Show
        when={ready()}
        fallback={
          <Show
            when={bundle.error()}
            fallback={
              <div class="col" style={{ gap: '8px' }}>
                <Skeleton height="30px" />
                <Skeleton height="30px" />
                <Skeleton height="30px" />
              </div>
            }
          >
            <Notice tone="error" title="Could not read the price table" action={<Button size="sm" onClick={() => void bundle.reload().catch(() => undefined)}>Try again</Button>}>
              {bundle.error()}
            </Notice>
          </Show>
        }
      >
        <Show when={rows.length > 8}>
          <SearchInput value={filter()} onInput={setFilter} label="Filter models" placeholder="Filter by model or provider" size="sm" />
        </Show>
        <Show when={tried() && errors().length}>
          <Notice tone="error" role="alert" title={`Fix ${plural(errors().length, 'row')} before saving`}>
            {errors().slice(0, 3).join('. ')}
            {errors().length > 3 ? '. …' : '.'}
          </Notice>
        </Show>
        <div class="pricing-wrap">
          <table class="pricing-table">
            <caption class="visually-hidden">Prices per million tokens, by model</caption>
            <thead>
              <tr>
                <th scope="col">Model</th>
                <For each={FIELDS}>{(f) => <th scope="col">{f.label}</th>}</For>
                <th scope="col">
                  <span class="visually-hidden">Source and actions</span>
                </th>
              </tr>
            </thead>
            <tbody>
              <For
                each={shown()}
                fallback={
                  <tr>
                    <td colSpan={5} class="costs-muted">
                      No model matches “{filter()}”.
                    </td>
                  </tr>
                }
              >
                {({ r, i }) => (
                  <tr>
                    <th scope="row" style={{ 'font-weight': 'normal', 'text-align': 'left' }}>
                      <Show
                        when={r.added}
                        fallback={
                          <span class="col" style={{ gap: '1px' }}>
                            <span class="pricing-model">{r.model_id}</span>
                            <span class="costs-muted" style={{ 'font-size': '11.5px' }}>
                              {PROVIDER_LABEL[r.provider_kind]}
                              {inUse().has(r.model_id) ? ' · in use' : ''}
                            </span>
                          </span>
                        }
                      >
                        <span class="col" style={{ gap: '4px' }}>
                          <input
                            id={`price-id-${r.key}`}
                            value={r.model_id}
                            placeholder="provider/model-id"
                            aria-label="Model id"
                            aria-invalid={tried() && idError(r) ? 'true' : undefined}
                            style={{ width: '100%', 'min-width': '180px' }}
                            onInput={(e) => setRows(i, 'model_id', e.currentTarget.value)}
                          />
                          <select
                            class="select"
                            aria-label="Provider"
                            value={r.provider_kind}
                            style={{ height: '30px', 'font-size': '12.5px' }}
                            onChange={(e) => setRows(i, 'provider_kind', e.currentTarget.value as ProviderKind)}
                          >
                            <For each={PROVIDERS}>{(k) => <option value={k}>{PROVIDER_LABEL[k]}</option>}</For>
                          </select>
                        </span>
                      </Show>
                    </th>
                    <For each={FIELDS}>
                      {(f) => (
                        <td>
                          <input
                            inputmode="decimal"
                            value={r[f.key]}
                            placeholder="0.00"
                            aria-label={`${f.label} price for ${r.model_id || 'the new model'}, dollars per million tokens`}
                            aria-invalid={(tried() || r.added) && r[f.key] !== '' && fieldError(r, f.key) ? 'true' : tried() && fieldError(r, f.key) && isChanged(r) ? 'true' : undefined}
                            onInput={(e) => setRows(i, f.key, e.currentTarget.value)}
                          />
                        </td>
                      )}
                    </For>
                    <td style={{ 'white-space': 'nowrap' }}>
                      <Show
                        when={!r.added}
                        fallback={<IconButton icon="close" label={`Remove ${r.model_id || 'the new row'}`} onClick={() => removeRow(r.key)} />}
                      >
                        <Show
                          when={isChanged(r)}
                          fallback={
                            <span class="costs-muted" style={{ 'font-size': '11.5px' }} title={r.updated_at ? `Updated ${ago(r.updated_at, now())}` : undefined}>
                              {r.source === 'USER' ? 'Yours' : 'Seed'}
                            </span>
                          }
                        >
                          <IconButton icon="undo" label={`Undo changes to ${r.model_id}`} onClick={() => resetRow(i)} />
                        </Show>
                      </Show>
                    </td>
                  </tr>
                )}
              </For>
            </tbody>
          </table>
        </div>
        <p class="costs-note" style={{ margin: 0 }}>
          Ollama models always cost nothing. A model missing from this table is charged a cautious $3.00 in and $15.00 out per million tokens, so it never looks free to the budget guard.
        </p>
      </Show>
    </Dialog>
  );
}
