// Hire step 2 (Hire-Prompt): the three prompt sections, Import .md, history (edit mode), the
// five layers of every turn and a preview of the compiled prompt built from the draft.

import { createMemo, createSignal, For, Show } from 'solid-js';
import { Button } from '../../components/ui/Button';
import { Tag } from '../../components/ui/Feedback';
import { TextArea } from '../../components/ui/Field';
import { Dialog, Popover } from '../../components/ui/Overlay';
import { clock, count } from '../../lib/format';
import type { CompiledPrompt } from '../../protocol';
import { office, query } from '../../stores/office';
import { toast, toastError } from '../../stores/ui';
import type { HireCtx } from './context';
import { approxTokens, draftLayer2, draftLayer3, parsePromptMarkdown, PROMPT_LAYERS, renderPrompt, toolsOn, TOOLS } from './draft';

const SECTIONS = [
  { key: 'mission_and_persona', label: 'Mission and persona', hint: (n: string) => `Who ${n} is and how they work`, rows: 3, err: 'mission' },
  { key: 'step_by_step_duties', label: 'Step-by-step duties', hint: () => 'What happens when a task lands on this desk', rows: 6, err: null },
  {
    key: 'constraints_and_rules',
    label: 'Constraints and rules',
    hint: () => 'Rules you save from a tap on the shoulder are added here',
    rows: 3,
    err: null,
  },
] as const;

const MAX_IMPORT = 64 * 1024;

export default function StepPrompt(props: { ctx: HireCtx }) {
  const c = props.ctx;
  const d = c.draft;
  let fileInput!: HTMLInputElement;
  let historyBtn!: HTMLButtonElement;
  const [historyOpen, setHistoryOpen] = createSignal(false);
  const [preview, setPreview] = createSignal(false);

  const tokens = createMemo(() => approxTokens(draftLayer2(d)));

  const importFile = async (file: File | undefined) => {
    if (!file) return;
    if (file.size > MAX_IMPORT) {
      toast({ text: `${file.name} is larger than 64 KB; keep a prompt shorter than that.`, tone: 'error' });
      return;
    }
    try {
      const parsed = parsePromptMarkdown(await file.text());
      c.setDraft('user_authored_prompt', parsed);
      const n = Object.values(parsed).filter((s) => s.trim()).length;
      toast(`Imported ${file.name} into ${n} of three sections.`);
    } catch (e) {
      toastError(e, 'Could not read the file');
    }
  };

  return (
    <div class="hire-grid">
      <div class="hire-main" style={{ gap: '14px' }}>
        <div class="row row--wrap" style={{ gap: '8px' }}>
          <h3 class="hire-h3" style={{ 'font-size': '15px' }}>
            {c.draft.name.trim() ? `${c.draft.name.trim()}’s prompt` : 'The prompt'}
          </h3>
          <Tag tone="working" size="sm">
            {c.versionLabel()}
          </Tag>
          <span class="grow" />
          <input
            ref={fileInput}
            type="file"
            accept=".md,.markdown,.txt,text/markdown,text/plain"
            class="visually-hidden"
            tabIndex={-1}
            aria-hidden="true"
            onChange={(e) => {
              void importFile(e.currentTarget.files?.[0]);
              e.currentTarget.value = '';
            }}
          />
          <Button size="sm" variant="secondary" icon="upload" onClick={() => fileInput.click()}>
            Import .md
          </Button>
          <Show
            when={c.mode === 'edit' && c.revisions().length}
            fallback={
              <Button size="sm" variant="secondary" icon="history" disabled>
                History · none yet
              </Button>
            }
          >
            <Button
              size="sm"
              variant="secondary"
              icon="history"
              ref={historyBtn}
              aria-expanded={historyOpen()}
              onClick={() => setHistoryOpen((v) => !v)}
            >
              History · {c.revisions().length}
            </Button>
          </Show>
        </div>

        <For each={SECTIONS}>
          {(s) => {
            const id = `p-${s.key}`;
            const error = () => (s.err ? c.errors()[s.err] : undefined);
            return (
              <div class="field">
                <label for={id} class="hire-label">
                  <span>{s.label}</span>
                  <span class="hire-label__hint">{s.hint(c.who())}</span>
                </label>
                <TextArea
                  id={id}
                  rows={s.rows}
                  value={d.user_authored_prompt[s.key]}
                  invalid={!!error()}
                  aria-describedby={error() ? `${id}-err` : undefined}
                  onInput={(e) => c.setDraft('user_authored_prompt', s.key, e.currentTarget.value)}
                />
                <Show when={error()}>
                  <span id={`${id}-err`} class="field__error" role="alert">
                    {error()}
                  </span>
                </Show>
              </div>
            );
          }}
        </For>
        <span class="hire-note">
          About {count(tokens())} tokens with the identity line. Billed at the cached rate after the first turn of a task.
        </span>
      </div>

      <aside class="hire-aside">
        <section class="hire-card" aria-labelledby="layers-h">
          <h3 id="layers-h" class="hire-h3">
            How every turn is assembled
          </h3>
          <ol class="hire-layers">
            <For each={PROMPT_LAYERS}>
              {(l) => (
                <li data-current={l.n === 2 ? 'true' : undefined}>
                  <span class="hire-layers__n">{l.n}</span>
                  <span class="hire-layers__text">
                    <span class="hire-layers__name">{l.n === 2 && c.draft.name.trim() ? `${c.draft.name.trim()}’s prompt` : l.name}</span>
                    <span class="hire-layers__desc">{l.desc}</span>
                  </span>
                  <span class="hire-layers__tag" data-cached={l.cached ? 'true' : 'false'}>
                    {l.cached ? 'Cached' : 'Live'}
                  </span>
                </li>
              )}
            </For>
          </ol>
          <Button variant="secondary" size="sm" block onClick={() => setPreview(true)}>
            Preview the compiled prompt
          </Button>
        </section>
        <p class="hire-aside__text">
          Hire, rename or rewire anyone and layer 3 rewrites itself. You never edit another employee’s prompt to make room for {c.who()}.
        </p>
      </aside>

      <Show when={historyOpen() && historyBtn}>
        <Popover anchor={historyBtn} label="Prompt history" onClose={() => setHistoryOpen(false)} placement="bottom-end" width={360}>
          <div class="menu-label">Saved versions</div>
          <For each={c.revisions()}>
            {(r) => (
              <button
                type="button"
                class="menu-item"
                onClick={() => {
                  c.setDraft('user_authored_prompt', { ...r.blueprint.user_authored_prompt });
                  setHistoryOpen(false);
                  toast(`Loaded the prompt from v${r.rev}. Save to make it current.`);
                }}
              >
                <span class="grow" style={{ 'min-width': 0 }}>
                  <strong>v{r.rev}</strong> · {r.note || r.source.toLowerCase()}
                </span>
                <span class="menu-item__meta">{clock(r.created_at)}</span>
              </button>
            )}
          </For>
        </Popover>
      </Show>

      <Show when={preview()}>
        <CompiledPreview ctx={c} onClose={() => setPreview(false)} />
      </Show>
    </div>
  );
}

/** The five layers with 2 and 3 built from the draft; 1 and 4 from the daemon when editing. */
function CompiledPreview(props: { ctx: HireCtx; onClose: () => void }) {
  const c = props.ctx;
  const [saved, setSaved] = createSignal<CompiledPrompt | null>(null);
  const agent = c.agent();
  if (agent) {
    query({ type: 'GetCompiledPrompt', agent_id: agent.id, task_id: agent.current_task_id }, 'CompiledPrompt')
      .then((r) => setSaved(r.prompt))
      .catch(() => setSaved(null));
  }
  const roster = createMemo(() => [
    ...c.team().map((a) => ({ name: a.name, title: a.title, role: a.role })),
    { name: c.draft.name || 'Unnamed', title: c.draft.title || 'No title', role: c.draft.role_key || 'ROLE_KEY' },
  ]);
  const tools = createMemo(() => {
    const on = toolsOn(c.draft.capabilities_and_sandbox);
    return TOOLS.filter((t) => on.has(t.id) && !t.later).map((t) => t.id);
  });
  const pinned = createMemo(() =>
    Object.values(office.docs)
      .filter((doc) => doc.pinned)
      .map((doc) => doc.path),
  );
  const layers = createMemo(() =>
    PROMPT_LAYERS.map((l) => {
      let text: string;
      let fromDraft = false;
      switch (l.n) {
        case 1:
          text =
            saved()?.layers.find((x) => x.layer === 1)?.text ??
            `Added by the office when a task starts: the tool syntax for ${tools().join(', ') || 'no tools'}, the handoff format and the library rules.`;
          break;
        case 2:
          text = draftLayer2(c.draft);
          fromDraft = true;
          break;
        case 3:
          text = draftLayer3(c.draft, roster());
          fromDraft = true;
          break;
        case 4:
          text =
            saved()?.layers.find((x) => x.layer === 4)?.text ??
            (pinned().length ? `Pinned for every agent: ${pinned().join(', ')}. Plus the closest code from the index.` : 'Nothing is pinned yet.');
          break;
        default:
          text = 'Built per task: the handoff packet, your directives and the tool output so far.';
      }
      return { ...l, text, fromDraft };
    }),
  );
  const total = createMemo(() => layers().reduce((s, l) => s + approxTokens(l.text), 0));

  return (
    <Dialog
      title={`Compiled prompt · ${c.who()} (${c.versionLabel()})`}
      subtitle={`About ${count(total())} tokens before the task payload. Layers 2 and 3 come from this draft; the office adds the rest when a task starts.`}
      size="editor"
      onClose={props.onClose}
      footer={
        <Button variant="secondary" onClick={props.onClose}>
          Close
        </Button>
      }
    >
      <div class="col" style={{ gap: '14px' }}>
        <For each={layers()}>
          {(l) => (
            <section class="col" style={{ gap: '6px' }}>
              <div class="row" style={{ gap: '8px' }}>
                <span class="overline">
                  Layer {l.n} · {l.name}
                </span>
                <span class="hire-layers__tag" data-cached={l.cached ? 'true' : 'false'}>
                  {l.cached ? 'Cached' : 'Live'}
                </span>
                <Show when={l.fromDraft}>
                  <Tag tone="info" size="sm">
                    From this draft
                  </Tag>
                </Show>
              </div>
              <pre class="code-block hire-pre">{l.text}</pre>
            </section>
          )}
        </For>
        <Show when={!renderPrompt(c.draft.user_authored_prompt)}>
          <span class="hire-note">Layer 2 is only the identity line until you write the three sections.</span>
        </Show>
      </div>
    </Dialog>
  );
}
