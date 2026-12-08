// Hire step 5 (Hire-Tools): tool cards, the folder-access table (None / Read / Read & write and
// the locked "Always hidden" row), behaviour switches, the command policy and "Ready to hire".

import { useNavigate } from '@solidjs/router';
import { createMemo, createSignal, For, Index, Show } from 'solid-js';
import { IconButton, LinkButton } from '../../components/ui/Button';
import { CheckGlyph, Tag } from '../../components/ui/Feedback';
import { TextInput } from '../../components/ui/Field';
import { Segmented, Switch } from '../../components/ui/Selection';
import { Icon } from '../../design/Icon';
import { modelLabel } from '../../lib/format';
import type { PolicyTier } from '../../protocol';
import type { HireCtx } from './context';
import { accessRows, ALWAYS_HIDDEN, applyAccess, readyList, seatPhrase, setTool, toolsOn, TOOLS, validGlob, type Access, type AccessRow } from './draft';

const ACCESS: { value: Access; label: string }[] = [
  { value: 'none', label: 'None' },
  { value: 'read', label: 'Read' },
  { value: 'rw', label: 'Read & write' },
];

const POLICY_GROUPS: { tier: PolicyTier; label: string; tone: 'allow' | 'ask' | 'deny' }[] = [
  { tier: 'ALLOW', label: 'Runs right away', tone: 'allow' },
  { tier: 'ASK', label: 'Asks you first', tone: 'ask' },
  { tier: 'DENY', label: 'Always blocked', tone: 'deny' },
];

export default function StepTools(props: { ctx: HireCtx }) {
  const c = props.ctx;
  const d = c.draft;
  const navigate = useNavigate();
  const caps = () => d.capabilities_and_sandbox;
  const on = createMemo(() => toolsOn(caps()));
  // Extra tools from templates or MCP (P4) keep a card of their own.
  const extraTools = createMemo(() => caps().allowed_tools.filter((t) => !TOOLS.some((x) => x.id === t) && !['fs_rw', 'read_only_all'].includes(t)));

  // Rows live here so a row set to None stays visible until you leave the step.
  const [rows, setRows] = createSignal<AccessRow[]>(accessRows(caps()));
  const commit = (next: AccessRow[]) => {
    setRows(next);
    const valid = next.filter((r) => r.path.trim());
    c.setDraft('capabilities_and_sandbox', applyAccess(valid));
  };
  const setAccess = (i: number, access: Access) => commit(rows().map((r, j) => (j === i ? { ...r, access } : r)));
  const setPath = (i: number, path: string) => commit(rows().map((r, j) => (j === i ? { ...r, path } : r)));
  const addRow = () => {
    const next = [...rows()];
    next.splice(Math.max(0, next.length - 1), 0, { path: '', access: 'read' });
    setRows(next);
  };
  const removeRow = (i: number) => commit(rows().filter((_, j) => j !== i));

  const policy = createMemo(() => c.settings()?.policy ?? []);
  const runsCommands = () => on().has('terminal_test') || caps().allowed_tools.includes('terminal_build');

  const ready = createMemo(() => {
    const slot = c.slots().find((s) => s.id === (c.mode === 'edit' ? c.agent()?.desk_slot : c.seat()));
    return readyList(d, {
      seat: seatPhrase(slot, c.slots().filter((s) => s.wing > 0)),
      version: c.versionLabel().replace(' · draft', ''),
      modelLabel,
    });
  });

  return (
    <div class="hire-grid">
      <div class="hire-main" style={{ gap: '14px' }}>
        <fieldset class="hire-fieldset">
          <legend>Tools</legend>
          <div class="tool-grid">
            <For each={TOOLS}>
              {(t) => (
                <label class="tool-card" data-on={on().has(t.id) ? 'true' : 'false'} data-later={t.later ? 'true' : undefined}>
                  <input
                    type="checkbox"
                    checked={on().has(t.id) && !t.later}
                    disabled={t.later}
                    onChange={(e) => c.setDraft('capabilities_and_sandbox', 'allowed_tools', setTool(caps(), t.id, e.currentTarget.checked))}
                  />
                  <span class="col" style={{ 'min-width': 0 }}>
                    <span class="tool-card__name">
                      {t.name} <span class="tool-card__id">{t.id}</span>
                      <Show when={t.later}>
                        <Tag size="sm">Later</Tag>
                      </Show>
                    </span>
                    <span class="tool-card__desc">{t.later ? 'Arrives with the browser sandbox in a later update.' : t.desc}</span>
                  </span>
                </label>
              )}
            </For>
            <For each={extraTools()}>
              {(t) => (
                <label class="tool-card" data-on="true">
                  <input
                    type="checkbox"
                    checked
                    onChange={() => c.setDraft('capabilities_and_sandbox', 'allowed_tools', (list) => list.filter((x) => x !== t))}
                  />
                  <span class="col" style={{ 'min-width': 0 }}>
                    <span class="tool-card__name">
                      {t.startsWith('mcp_') ? t.slice(4) : t} <span class="tool-card__id">{t}</span>
                    </span>
                    <span class="tool-card__desc">{t.startsWith('mcp_') ? 'Through an MCP server.' : 'From the template.'}</span>
                  </span>
                </label>
              )}
            </For>
          </div>
        </fieldset>

        <section class="col" style={{ gap: '6px' }} aria-labelledby="paths-h">
          <div class="route-section__head">
            <h3 id="paths-h" class="hire-h3">
              Folder access
            </h3>
            <LinkButton onClick={addRow}>+ Add a folder</LinkButton>
          </div>
          <div class="table-wrap">
            <table class="table access-table">
              <tbody>
                <Index each={rows()}>
                  {(r, i) => (
                    <tr>
                      <th scope="row">
                        <Show
                          when={r().path === '**'}
                          fallback={
                            <TextInput
                              mono
                              class="access-path"
                              value={r().path}
                              placeholder="docs/security/**"
                              aria-label="Folder or pattern"
                              invalid={!!r().path && !validGlob(r().path)}
                              onInput={(e) => setPath(i, e.currentTarget.value)}
                            />
                          }
                        >
                          <span class="access-rest">Everything else</span>
                        </Show>
                      </th>
                      <td class="access-cell">
                        <Segmented
                          size="sm"
                          label={`Access for ${r().path === '**' ? 'everything else' : r().path || 'the new folder'}`}
                          options={ACCESS}
                          value={r().access}
                          onChange={(v) => setAccess(i, v)}
                        />
                        <Show when={r().path !== '**'} fallback={<span class="access-spacer" />}>
                          <IconButton icon="close" size="sm" label={`Remove ${r().path || 'this row'}`} onClick={() => removeRow(i)} />
                        </Show>
                      </td>
                    </tr>
                  )}
                </Index>
                <tr>
                  <th scope="row">
                    <span class="access-hidden">{ALWAYS_HIDDEN.join('  ')}</span>
                  </th>
                  <td class="access-cell">
                    <span class="access-lock">
                      <Icon name="lock" size={16} />
                      Always hidden
                    </span>
                    <span class="access-spacer" />
                  </td>
                </tr>
              </tbody>
            </table>
          </div>
          <Show when={c.errors().paths}>
            <span class="field__error" role="alert">
              {c.errors().paths}
            </span>
          </Show>
          <Show when={on().has('fs_write') && !caps().writable_paths.length}>
            <span class="hire-note">Write files is on, but no folder allows writing yet.</span>
          </Show>
        </section>

        <section class="col" style={{ gap: '2px' }} aria-labelledby="beh-h">
          <h3 id="beh-h" class="hire-h3" style={{ 'margin-bottom': '4px' }}>
            Behavior
          </h3>
          <BehaviorSwitch
            id="f-sub"
            label="Can split work into subtasks"
            checked={caps().can_spawn_subtasks}
            onChange={(v) => c.setDraft('capabilities_and_sandbox', 'can_spawn_subtasks', v)}
          />
          <BehaviorSwitch
            id="f-auto"
            label="Picks up queued work without being asked"
            checked={caps().auto_accept_from_queue}
            onChange={(v) => c.setDraft('capabilities_and_sandbox', 'auto_accept_from_queue', v)}
          />
          <BehaviorSwitch
            id="f-pkg"
            label="May request package installs (you approve each one)"
            checked={caps().allow_package_network}
            onChange={(v) => c.setDraft('capabilities_and_sandbox', 'allow_package_network', v)}
          />
        </section>
      </div>

      <aside class="hire-aside">
        <section class="hire-card" aria-labelledby="pol-h">
          <h3 id="pol-h" class="hire-h3">
            Commands {c.who()} may run
          </h3>
          <Show when={runsCommands()} fallback={<span class="hire-aside__text">Run tests is off, so {c.who()} runs no commands.</span>}>
            <For each={POLICY_GROUPS}>
              {(g) => {
                const rules = () => policy().filter((r) => r.tier === g.tier);
                return (
                  <div class="policy-group" data-tone={g.tone}>
                    <span class="policy-group__label">
                      <i aria-hidden="true" />
                      {g.label}
                    </span>
                    <span class="policy-group__cmds">
                      <For each={rules().slice(0, 6)} fallback={<span class="hire-muted">None</span>}>
                        {(r) => <span class="policy-cmd">{r.pattern}</span>}
                      </For>
                      <Show when={rules().length > 6}>
                        <span class="hire-muted">+{rules().length - 6} more</span>
                      </Show>
                    </span>
                  </div>
                );
              }}
            </For>
            <Show when={!c.settings()}>
              <span class="hire-muted">Loading the command policy…</span>
            </Show>
          </Show>
          <button
            type="button"
            class="link"
            style={{ 'align-self': 'flex-start' }}
            onClick={() => {
              c.close();
              navigate('/settings#policy');
            }}
          >
            Edit the policy in Settings
          </button>
        </section>
        <section class="hire-card hire-card--subtle" aria-labelledby="ready-h">
          <h3 id="ready-h" class="hire-h3">
            {c.mode === 'edit' ? 'Ready to save' : 'Ready to hire'}
          </h3>
          <ul class="ready-list">
            <For each={ready()}>
              {(r) => (
                <li>
                  <CheckGlyph size={16} color="var(--idle)" />
                  <span>
                    <strong>{r.k}</strong> <span class="ready-list__v">{r.v}</span>
                  </span>
                </li>
              )}
            </For>
          </ul>
        </section>
      </aside>
    </div>
  );
}

function BehaviorSwitch(props: { id: string; label: string; checked: boolean; onChange: (v: boolean) => void }) {
  return (
    <div class="behavior-row">
      <Switch checked={props.checked} labelledBy={props.id} onChange={props.onChange} />
      <span id={props.id}>{props.label}</span>
    </div>
  );
}
