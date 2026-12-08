// Hire step 1 (Hire-Identity): template chips, name / title / role key / group, the eight
// tints, and the seat picker fed by the floor layout, with a desk preview.

import { createMemo, For, Show } from 'solid-js';
import { AgentAvatar } from '../../components/product/Agent';
import { Field, Select, TextInput } from '../../components/ui/Field';
import { Tag } from '../../components/ui/Feedback';
import { initial, listJoin, modelLabel } from '../../lib/format';
import type { DeskSlot } from '../../protocol';
import { shortRole, tintInk } from '../../stores/selectors';
import type { HireCtx } from './context';
import { GROUPS, isCeoTarget, PREVIOUS_SENDER, roleKeyFrom, SCRUM_TINT, seatName, templateLabel, TINTS } from './draft';

export default function StepIdentity(props: { ctx: HireCtx }) {
  const c = props.ctx;
  const d = c.draft;
  const err = (k: string) => c.errors()[k];
  const scrum = () => !!c.agent()?.is_fixed;

  const roleTemplates = createMemo(() => (c.templates()?.roles ?? []).filter((t) => t.key !== 'SCRUM_MASTER'));
  const sameRole = createMemo(() => c.team().filter((a) => a.role === d.role_key.trim().toUpperCase()));

  // Seats: base room first, then the wings the office adds past twelve people.
  const occupant = (s: DeskSlot) => c.team().find((a) => a.desk_slot === s.id) ?? null;
  const wingSlots = createMemo(() => c.slots().filter((s) => s.wing > 0));
  const selected = createMemo(() => c.slots().find((s) => s.id === c.seat()) ?? null);
  const openCount = createMemo(() => c.slots().filter((s) => !occupant(s) && s.id !== c.agent()?.desk_slot).length);

  const groups = createMemo(() => {
    const list: string[] = [...GROUPS];
    if (d.category_tag && !list.includes(d.category_tag)) list.unshift(d.category_tag);
    return [{ value: '', label: 'No group' }, ...list.map((g) => ({ value: g, label: g }))];
  });

  const handsOff = createMemo(() => {
    const out: string[] = [];
    for (const r of d.collaboration_topology.hands_off_to) {
      let label: string;
      if (r.target_role === PREVIOUS_SENDER) label = 'back to the sender';
      else if (r.target_role.toUpperCase() === 'DONE') label = 'done';
      else if (isCeoTarget(r.target_role)) label = 'you, for approval';
      else {
        const people = c.team().filter((a) => a.role === r.target_role);
        label = people.length ? people.map((p) => p.name).join(', ') : `${r.target_role} (nobody yet)`;
      }
      if (!out.includes(label)) out.push(label);
    }
    return out.length ? listJoin(out, 'or') : 'Nobody yet (the task ends)';
  });

  const setTitle = (title: string) => {
    // The role key follows the title until you type your own.
    const followed = !d.role_key || d.role_key === roleKeyFrom(d.title);
    c.setDraft('title', title);
    if (followed && c.mode === 'new' && !c.templateKey()) c.setDraft('role_key', roleKeyFrom(title));
  };

  return (
    <div class="hire-grid">
      <div class="hire-main">
        <Show when={c.mode === 'new'}>
          <fieldset class="hire-fieldset">
            <legend>Start from</legend>
            <div class="hire-chips">
              <button type="button" class="chip hire-chip" aria-pressed={c.templateKey() === null && c.origin() === 'Blank'} onClick={() => c.applyTemplate(null)}>
                Blank
              </button>
              <Show when={c.origin().startsWith('Clone of')}>
                <button type="button" class="chip hire-chip" aria-pressed="true" title="Prefilled from a colleague's current blueprint">
                  {c.origin()}
                </button>
              </Show>
              <For each={roleTemplates()}>
                {(t) => (
                  <button type="button" class="chip hire-chip" aria-pressed={c.templateKey() === t.key} title={t.summary} onClick={() => c.applyTemplate(t.key)}>
                    {templateLabel(t.key)}
                  </button>
                )}
              </For>
              <Show when={!c.templates()}>
                <span class="hire-muted">Loading templates…</span>
              </Show>
            </div>
            <p class="hire-note">Templates only fill in the next tabs. Every field stays yours to rewrite.</p>
          </fieldset>
        </Show>

        <div class="hire-fields">
          <Field label="Name" id="h-name" error={err('name')}>
            {(f) => (
              <TextInput
                id={f.id}
                value={d.name}
                maxLength={40}
                autocomplete="off"
                aria-describedby={f.describedBy}
                invalid={f.invalid}
                data-autofocus
                onInput={(e) => c.setDraft('name', e.currentTarget.value)}
              />
            )}
          </Field>
          <Field label="Job title" id="h-title" error={err('title')}>
            {(f) => (
              <TextInput
                id={f.id}
                value={d.title}
                maxLength={80}
                aria-describedby={f.describedBy}
                invalid={f.invalid}
                onInput={(e) => setTitle(e.currentTarget.value)}
              />
            )}
          </Field>
          <Field
            label="Role key"
            id="h-key"
            error={err('role_key')}
            hint={
              <Show when={sameRole().length} fallback="Routing rules and board cards refer to this key.">
                {listJoin(sameRole().map((a) => a.name))} already {sameRole().length === 1 ? 'holds' : 'hold'} this role; work for it goes to
                whoever is free.
              </Show>
            }
          >
            {(f) => (
              <TextInput
                id={f.id}
                mono
                value={d.role_key}
                maxLength={40}
                spellcheck={false}
                autocomplete="off"
                disabled={scrum()}
                aria-describedby={f.describedBy}
                invalid={f.invalid}
                onInput={(e) => {
                  const el = e.currentTarget;
                  const at = el.selectionStart;
                  const v = el.value.toUpperCase().replace(/[^A-Z0-9_]/g, '_');
                  c.setDraft('role_key', v);
                  if (el.value !== v) {
                    el.value = v;
                    if (at !== null) el.setSelectionRange(at, at);
                  }
                }}
              />
            )}
          </Field>
          <Field label="Group" id="h-group">
            {(f) => (
              <Select id={f.id} options={groups()} value={d.category_tag ?? ''} onChange={(v) => c.setDraft('category_tag', v || null)} />
            )}
          </Field>
        </div>

        <fieldset class="hire-fieldset" aria-describedby={err('tint') ? 'h-tint-err' : undefined}>
          <legend>Avatar color</legend>
          <div class="hire-tints">
            <Show when={scrum()}>
              <button type="button" class="hire-tint" aria-pressed="true" aria-label="Navy (the Scrum Master's)" disabled>
                <span style={{ background: SCRUM_TINT, color: '#FFFFFF' }}>{initial(d.name || 'S')}</span>
              </button>
            </Show>
            <Show when={!scrum()}>
              <For each={TINTS}>
                {(t) => (
                  <button
                    type="button"
                    class="hire-tint"
                    aria-pressed={d.avatar_config.badge_color.toUpperCase() === t.hex.toUpperCase()}
                    aria-label={t.name}
                    title={t.name}
                    onClick={() => c.setDraft('avatar_config', 'badge_color', t.hex)}
                  >
                    <span style={{ background: t.hex, color: tintInk(t.hex) }}>{initial(d.name || '?')}</span>
                  </button>
                )}
              </For>
            </Show>
          </div>
          <Show when={err('tint')}>
            <span id="h-tint-err" class="field__error" role="alert">
              {err('tint')}
            </span>
          </Show>
        </fieldset>
      </div>

      <aside class="hire-aside">
        <section class="col" style={{ gap: '8px' }} aria-labelledby="seat-h">
          <div class="row row--between" style={{ 'align-items': 'baseline' }}>
            <h3 id="seat-h" class="hire-h3">
              Desk on the floor
            </h3>
            <span class="hire-mono-muted">{selected() ? `x ${selected()!.x} · y ${selected()!.y}` : ''}</span>
          </div>
          <div class="seat-grid" role="group" aria-label="Desks">
            <For each={c.slots()}>
              {(s) => {
                const who = () => occupant(s);
                const mine = () => c.mode === 'edit' && c.agent()?.desk_slot === s.id;
                return (
                  <Show
                    when={!who() && !mine()}
                    fallback={
                      <span class="seat seat--taken" data-mine={mine() ? 'true' : undefined} title={`${seatName(s, wingSlots())} · ${mine() ? d.name : who()?.name}`}>
                        <span
                          class="seat__token"
                          style={{
                            background: mine() ? d.avatar_config.badge_color : who()!.avatar_tint,
                            color: tintInk(mine() ? d.avatar_config.badge_color : who()!.avatar_tint),
                          }}
                        >
                          {initial(mine() ? d.name || '?' : who()!.name)}
                        </span>
                      </span>
                    }
                  >
                    <button
                      type="button"
                      class="seat seat--open"
                      aria-pressed={c.seat() === s.id}
                      aria-label={`${seatName(s, wingSlots())}, open`}
                      disabled={c.mode === 'edit'}
                      onClick={() => c.setSeat(c.seat() === s.id ? null : s.id)}
                    >
                      {c.seat() === s.id ? d.name.trim() || 'Yours' : 'Open'}
                    </button>
                  </Show>
                );
              }}
            </For>
            <Show when={openCount() === 0 && c.mode === 'new'}>
              <span class="seat seat--wing" title="The office adds a wing when every desk is taken">
                New wing
              </span>
            </Show>
          </div>
          <span class="hire-note">
            <Show when={c.mode === 'edit'} fallback="Past 12 employees the office adds a new wing automatically.">
              Desks stay put when you edit someone.
            </Show>
          </span>
          <Show when={err('seat')}>
            <span class="field__error" role="alert">
              {err('seat')}
            </span>
          </Show>
        </section>

        <section class="hire-card hire-card--subtle" aria-labelledby="pv-h">
          <h3 id="pv-h" class="overline" style={{ margin: 0 }}>
            Desk preview
          </h3>
          <div class="row" style={{ gap: '12px' }}>
            <AgentAvatar name={d.name || '?'} tint={d.avatar_config.badge_color} state="idle" size={46} />
            <span class="col" style={{ 'min-width': 0 }}>
              <span class="hire-preview__name">
                {d.name || 'Unnamed'} <span>· {d.title || 'No title yet'}</span>
              </span>
              <span class="hire-mono-muted">{d.role_key || 'ROLE_KEY'}</span>
            </span>
          </div>
          <dl class="hire-dl">
            <dt>Template</dt>
            <dd>{c.mode === 'edit' ? `Current ${c.origin()}` : c.origin()}</dd>
            <dt>Model</dt>
            <dd>{modelLabel(d.llm_config.primary_model)}</dd>
            <dt>Hands off to</dt>
            <dd>{handsOff()}</dd>
            <dt>Desk</dt>
            <dd>
              {c.mode === 'edit'
                ? seatName(c.slots().find((s) => s.id === c.agent()?.desk_slot), wingSlots())
                : selected()
                  ? seatName(selected(), wingSlots())
                  : openCount()
                    ? 'Any open desk (the office picks)'
                    : 'A desk in a new wing'}
            </dd>
          </dl>
          <Show when={sameRole().length && c.mode === 'new'}>
            <Tag tone="info" size="sm">
              Shares the {shortRole({ role: d.role_key, title: d.title })} role with {listJoin(sameRole().map((a) => a.name))}
            </Tag>
          </Show>
        </section>
      </aside>
    </div>
  );
}
