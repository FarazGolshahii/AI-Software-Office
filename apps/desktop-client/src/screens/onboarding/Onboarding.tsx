// Set up your office (plan P2.5, Onboarding artboard): connect a model provider, choose the
// workspace folder, seat a team and set the safety defaults. Keys go to the keychain through the
// daemon; the folder is checked by the daemon; the team, folder and budget wait for Your desk,
// where the project is named and started.

import { useNavigate } from '@solidjs/router';
import { createEffect, createMemo, createSignal, For, Match, on, Show, Switch as Choose, type JSX } from 'solid-js';
import { AgentAvatar } from '../../components/product/Agent';
import { LogoMark } from '../../components/shell/LogoMark';
import { WaitForOffice } from '../../components/shell/Wait';
import { ROUTES } from '../../components/shell/nav';
import { Button, LinkButton } from '../../components/ui/Button';
import { Notice, Skeleton, Tag } from '../../components/ui/Feedback';
import { MoneyInput, parseMoney, TextInput } from '../../components/ui/Field';
import { Switch } from '../../components/ui/Selection';
import { Icon } from '../../design/Icon';
import { plural } from '../../lib/format';
import { canPickPaths, pickFolder } from '../../lib/native';
import type { Provider, ProviderKind, WorkspaceCheck } from '../../protocol';
import { loadSettings, useSettings, useTemplates } from '../../stores/catalog';
import { office, query, request } from '../../stores/office';
import { toast, toastError } from '../../stores/ui';
import { OLLAMA_URL } from '../settings/model';
import {
  askChanges,
  askState,
  canUseWorkspace,
  loadSetup,
  markOnboarded,
  presetSeats,
  saveSetup,
  seatCount,
  slugOf,
  teamBlurb,
  teamSeats,
  workspaceChecks,
  type ImportedPreset,
  type Seat,
} from './setup';
import './onboarding.css';

const STEPS = [
  { label: 'Connect a model', sub: 'OpenRouter, Anthropic, OpenAI or local' },
  { label: 'Choose a workspace', sub: 'The only folder agents can touch' },
  { label: 'Seat your team', sub: 'Start from a template' },
  { label: 'Safety and limits', sub: 'Sandbox, approvals, budget' },
] as const;

const PROVIDERS: { kind: ProviderKind; name: string; desc: string; rec?: boolean; keyLabel?: string }[] = [
  { kind: 'OPENROUTER', name: 'OpenRouter', desc: 'One key for Claude, GPT, DeepSeek, Gemini and Qwen models.', rec: true, keyLabel: 'OpenRouter API key' },
  { kind: 'ANTHROPIC', name: 'Anthropic', desc: 'Native API with prompt caching, which cuts the cost of repeated context.', keyLabel: 'Anthropic API key' },
  { kind: 'OPENAI_COMPATIBLE', name: 'OpenAI-compatible', desc: 'Any endpoint that speaks the OpenAI API, including your own.', keyLabel: 'API key' },
  { kind: 'OLLAMA', name: 'Local model', desc: 'Ollama on this computer. Free, private and offline.' },
];

const reachable = (p: Provider | undefined | null) => !!p && (p.status === 'CONNECTED' || p.status === 'FOUND');

export default function Onboarding() {
  return (
    <WaitForOffice>
      <OnboardingFlow />
    </WaitForOffice>
  );
}

function OnboardingFlow() {
  const navigate = useNavigate();
  const saved = loadSetup();
  const templates = useTemplates();
  const settings = useSettings();

  const providers = () => Object.values(office.providers);
  const anyReachable = () => providers().some(reachable);
  const [step, setStep] = createSignal(anyReachable() ? (saved.workspace ? 3 : 2) : 1);
  const [skippedProvider, setSkippedProvider] = createSignal(false);

  // Step 2
  const [workspace, setWorkspace] = createSignal<string | null>(saved.workspace);
  const [check, setCheck] = createSignal<WorkspaceCheck | null>(null);
  const [checking, setChecking] = createSignal(false);
  const [checkError, setCheckError] = createSignal<string | null>(null);

  // Step 3
  const [team, setTeam] = createSignal(saved.team);
  const [preset, setPreset] = createSignal<ImportedPreset | null>(saved.preset);

  // Step 4
  const [askInstall, setAskInstall] = createSignal(true);
  const [askDelete, setAskDelete] = createSignal(true);
  const [askLoaded, setAskLoaded] = createSignal(false);
  const [budget, setBudget] = createSignal(saved.budget.toFixed(2));
  const [finishing, setFinishing] = createSignal(false);
  const [tried, setTried] = createSignal<Record<number, boolean>>({});

  createEffect(
    on(settings.data, (b) => {
      if (!b || askLoaded()) return;
      const s = askState(b.policy);
      setAskInstall(s.install);
      setAskDelete(s.del);
      setAskLoaded(true);
    }),
  );

  async function inspect(path: string) {
    setChecking(true);
    setCheckError(null);
    try {
      const r = await query({ type: 'CheckWorkspace', path }, 'Workspace');
      setCheck(r.check);
      setWorkspace(r.check.path || path);
    } catch (e) {
      setCheck(null);
      setCheckError(e instanceof Error ? e.message : String(e));
    } finally {
      setChecking(false);
    }
  }
  // A folder chosen on an earlier visit is checked again.
  if (saved.workspace) void inspect(saved.workspace);

  const teamSeatsNow = createMemo<Seat[]>(() => {
    if (team() === 'import') return preset()?.json ? (presetSeats(preset()!.json!)?.seats ?? []) : [];
    const t = templates()?.teams.find((x) => x.key === team());
    return teamSeats(t ?? null, templates()?.roles ?? []);
  });

  const budgetValue = () => parseMoney(budget());
  const ready = (n: number): boolean => {
    switch (n) {
      case 1:
        return anyReachable() || skippedProvider();
      case 2:
        return canUseWorkspace(check());
      case 3:
        return team() !== 'import' ? !!templates()?.teams.some((t) => t.key === team()) || !templates() : teamSeatsNow().length > 0;
      default:
        return Number.isFinite(budgetValue()) && budgetValue() > 0;
    }
  };
  const stepError = (n: number): string | null => {
    if (!tried()[n] || ready(n)) return null;
    switch (n) {
      case 1:
        return 'Connect a provider and test it, or choose to connect one later.';
      case 2:
        return check() ? 'This folder cannot be used. Fix what is marked above, or choose another.' : 'Choose the folder agents may work in.';
      case 3:
        return 'Choose a template, or a preset file that holds a team.';
      default:
        return 'Enter a default budget, like 10.00.';
    }
  };

  function go(n: number) {
    setStep(Math.max(1, Math.min(4, n)));
    queueMicrotask(() => document.getElementById('step-h')?.focus());
  }
  function next() {
    const n = step();
    setTried((t) => ({ ...t, [n]: true }));
    if (!ready(n)) return;
    go(n + 1);
  }

  async function finish() {
    setTried({ 1: true, 2: true, 3: true, 4: true });
    const bad = [1, 2, 3, 4].find((n) => !ready(n));
    if (bad) {
      go(bad);
      return;
    }
    setFinishing(true);
    try {
      const b = settings.data() ?? (await loadSettings().catch(() => null));
      if (b) {
        const change = askChanges(b.policy, askInstall(), askDelete());
        if (change.add.length || change.remove.length) {
          await request({ type: 'UpdateSettings', app: { policy_add: change.add, policy_remove: change.remove } });
          void loadSettings(true).catch(() => undefined);
        }
      }
      saveSetup({ workspace: workspace(), team: team(), preset: team() === 'import' ? preset() : null, budget: budgetValue() });
      markOnboarded();
      navigate(ROUTES.desk, { replace: true });
    } catch (e) {
      toastError(e, 'Could not save your choices');
    } finally {
      setFinishing(false);
    }
  }

  const stepDone = (n: number) => n < step() && ready(n);

  return (
    <div class="onb">
      <header class="onb-head">
        <span class="onb-brand">
          <LogoMark size={28} />
          <span>AI Office</span>
        </span>
        <span class="onb-count">
          Step <strong>{step()}</strong> of 4
        </span>
      </header>

      <div class="onb-main">
        <div class="onb-wrap">
          <aside class="onb-aside">
            <div>
              <h1>Set up your office</h1>
              <p>Four steps. Your code, prompts and history stay on this computer; only the model providers you connect ever see a request.</p>
            </div>
            <ol aria-label="Setup steps" class="onb-steps">
              <For each={STEPS}>
                {(s, i) => {
                  const n = i() + 1;
                  return (
                    <li>
                      <button type="button" class="onb-step" aria-current={step() === n ? 'step' : undefined} onClick={() => go(n)}>
                        <Show
                          when={stepDone(n)}
                          fallback={
                            <span class="onb-step__n" aria-hidden="true">
                              {n}
                            </span>
                          }
                        >
                          <svg width="28" height="28" viewBox="0 0 28 28" aria-hidden="true" class="onb-step__done">
                            <circle cx="14" cy="14" r="14" />
                            <path d="M9 14.4 12.4 17.6 19 10.8" />
                          </svg>
                        </Show>
                        <span class="onb-step__text">
                          <span>
                            {s.label}
                            <Show when={stepDone(n)}>
                              <span class="visually-hidden"> (done)</span>
                            </Show>
                          </span>
                          <span>{s.sub}</span>
                        </span>
                      </button>
                    </li>
                  );
                }}
              </For>
            </ol>
          </aside>

          <section class="onb-card" aria-labelledby="step-h">
            <div class="onb-body">
              <Choose>
                <Match when={step() === 1}>
                  <ProviderStep onSkip={() => (setSkippedProvider(true), go(2))} />
                </Match>
                <Match when={step() === 2}>
                  <StepHead title="Choose a workspace folder">Agents can read and write only inside this folder. To them, nothing outside it exists.</StepHead>
                  <WorkspacePicker
                    path={workspace()}
                    check={check()}
                    checking={checking()}
                    error={checkError()}
                    onPick={(p) => void inspect(p)}
                    onCheck={(c) => setCheck(c)}
                  />
                </Match>
                <Match when={step() === 3}>
                  <StepHead title="Seat your team">Start from a template. Every prompt, model and route stays editable — nothing about a role is fixed.</StepHead>
                  <fieldset class="onb-cards">
                    <legend class="visually-hidden">Team template</legend>
                    <Show when={templates()} fallback={<><Skeleton height="88px" /><Skeleton height="88px" /></>}>
                      <For each={templates()!.teams}>
                        {(t) => (
                          <ChoiceCard name="team" checked={team() === t.key} onPick={() => setTeam(t.key)} title={t.name} meta={seatCount(t.roles.length)}>
                            {teamBlurb(t)}
                          </ChoiceCard>
                        )}
                      </For>
                    </Show>
                    <ChoiceCard name="team" checked={team() === 'import'} onPick={() => setTeam('import')} title="Import a team preset" meta=".office-team.json">
                      Bring employees, prompts, models and routes from another project.
                    </ChoiceCard>
                  </fieldset>
                  <Show when={team() === 'import'}>
                    <PresetPicker preset={preset()} onPick={setPreset} />
                  </Show>
                  <div class="onb-seats">
                    <span class="onb-overline">Seats on the floor</span>
                    <div class="onb-seats__list">
                      <For each={teamSeatsNow()} fallback={<span class="onb-muted">{team() === 'import' ? 'Choose a preset file to see who it seats.' : 'Loading the team…'}</span>}>
                        {(m) => (
                          <span class="onb-seat">
                            <AgentAvatar name={m.name} tint={m.tint} size={28} />
                            <span>
                              <strong>{m.name}</strong> <span class="onb-muted">{m.short}</span>
                            </span>
                          </span>
                        )}
                      </For>
                    </div>
                  </div>
                </Match>
                <Match when={step() === 4}>
                  <StepHead title="Safety and limits">Defaults that keep autonomous agents from surprising you. All of them live in Settings later.</StepHead>
                  <div class="onb-rows">
                    <div class="onb-row">
                      <span class="onb-row__text">
                        <span class="onb-row__title">{office.sandbox.docker_available ? 'Builds and tests run in containers' : 'Builds and tests run as a restricted process'}</span>
                        <span class="onb-row__desc">
                          {office.sandbox.docker_available
                            ? 'Docker found. Each command gets a throwaway container with no network, 1 GB of memory and 2 CPUs.'
                            : 'Docker was not found. Commands run in the workspace with an empty environment and a time limit; install Docker Desktop for throwaway containers.'}
                        </span>
                      </span>
                      <Tag tone={office.sandbox.docker_available ? 'done' : 'neutral'}>{office.sandbox.docker_available ? 'Sandbox ready' : 'Restricted process'}</Tag>
                    </div>
                    <div class="onb-row">
                      <span class="onb-row__text">
                        <span id="tg-install" class="onb-row__title">
                          Ask me before installing packages
                        </span>
                        <span class="onb-row__desc">npm install, cargo add and pip install pause the task until you approve.</span>
                      </span>
                      <Switch checked={askInstall()} onChange={setAskInstall} labelledBy="tg-install" />
                    </div>
                    <div class="onb-row">
                      <span class="onb-row__text">
                        <span id="tg-delete" class="onb-row__title">
                          Ask me before deleting folders
                        </span>
                        <span class="onb-row__desc">Any rm -rf inside the workspace waits for you.</span>
                      </span>
                      <Switch checked={askDelete()} onChange={setAskDelete} labelledBy="tg-delete" />
                    </div>
                    <div class="onb-row">
                      <span class="onb-row__text">
                        <span class="onb-row__title">Always blocked</span>
                        <span class="onb-row__desc">
                          <BlockedList /> and other host-level commands.
                        </span>
                      </span>
                      <Tag icon="lock">Locked</Tag>
                    </div>
                    <div class="onb-row">
                      <span class="onb-row__text">
                        <label for="def-budget" class="onb-row__title">
                          Default budget per project
                        </label>
                        <span id="def-budget-hint" class="onb-row__desc">
                          Sam warns you at 80%. At 100% every agent pauses until you raise it.
                        </span>
                      </span>
                      <MoneyInput id="def-budget" value={budget()} invalid={!!stepError(4)} describedBy="def-budget-hint" onInput={setBudget} />
                    </div>
                  </div>
                </Match>
              </Choose>
              <Show when={stepError(step())}>
                <Notice tone="error" role="alert">
                  {stepError(step())}
                </Notice>
              </Show>
            </div>
            <footer class="onb-foot">
              <Button size="lg" disabled={step() === 1} onClick={() => go(step() - 1)}>
                Back
              </Button>
              <Show
                when={step() < 4}
                fallback={
                  <Button size="lg" variant="primary" trailingIcon="next" busy={finishing()} onClick={() => void finish()}>
                    Open the office
                  </Button>
                }
              >
                <Button size="lg" variant="primary" onClick={next}>
                  Continue
                </Button>
              </Show>
            </footer>
          </section>
        </div>
      </div>
    </div>
  );
}

function StepHead(props: { title: string; children: JSX.Element }) {
  return (
    <div>
      <h2 id="step-h" class="onb-h2" tabIndex={-1}>
        {props.title}
      </h2>
      <p class="onb-lede">{props.children}</p>
    </div>
  );
}

function ChoiceCard(props: { name: string; checked: boolean; onPick: () => void; title: string; meta?: string; rec?: boolean; status?: JSX.Element; children: JSX.Element }) {
  return (
    <label class="onb-choice" data-on={props.checked ? 'true' : undefined}>
      <input type="radio" name={props.name} checked={props.checked} onChange={() => props.onPick()} />
      <span class="onb-choice__text">
        <span class="onb-choice__title">
          <span>{props.title}</span>
          <Show when={props.rec}>
            <Tag tone="info" size="sm">
              Recommended
            </Tag>
          </Show>
          <Show when={props.meta}>
            <span class="onb-choice__meta">{props.meta}</span>
          </Show>
          {props.status}
        </span>
        <span class="onb-choice__desc">{props.children}</span>
      </span>
    </label>
  );
}

// ---- Step 1: a provider ------------------------------------------------------------------------

function ProviderStep(props: { onSkip: () => void }) {
  const existing = (k: ProviderKind) => Object.values(office.providers).find((p) => p.kind === k) ?? null;
  const first = PROVIDERS.find((p) => reachable(existing(p.kind)))?.kind ?? 'OPENROUTER';
  const [kind, setKind] = createSignal<ProviderKind>(first);
  const [key, setKey] = createSignal('');
  const [url, setUrl] = createSignal(existing('OLLAMA')?.base_url ?? OLLAMA_URL);
  const [busy, setBusy] = createSignal(false);
  const [result, setResult] = createSignal<{ ok: boolean; text: string } | null>(null);
  const meta = () => PROVIDERS.find((p) => p.kind === kind())!;
  const current = () => existing(kind());
  const needsKey = () => kind() !== 'OLLAMA';
  const needsUrl = () => kind() === 'OLLAMA' || kind() === 'OPENAI_COMPATIBLE';

  createEffect(
    on(kind, () => {
      setResult(null);
      setKey('');
      if (kind() === 'OPENAI_COMPATIBLE') setUrl(existing('OPENAI_COMPATIBLE')?.base_url ?? '');
      if (kind() === 'OLLAMA') setUrl(existing('OLLAMA')?.base_url ?? OLLAMA_URL);
    }),
  );

  async function test() {
    if (needsKey() && !key().trim() && !current()?.key_ref) {
      setResult({ ok: false, text: 'Paste your API key first.' });
      return;
    }
    if (needsUrl() && !/^https?:\/\/\S+$/i.test(url().trim())) {
      setResult({ ok: false, text: 'Enter the server address, starting with http:// or https://.' });
      return;
    }
    setBusy(true);
    setResult(null);
    try {
      let id = current()?.id ?? null;
      if (key().trim() || !id || needsUrl()) {
        const r = await request({
          type: 'SaveProviderKey',
          kind: kind(),
          provider_id: id,
          base_url: needsUrl() ? url().trim() : null,
          api_key: needsKey() && key().trim() ? key().trim() : null,
        });
        setKey('');
        if (r && r.kind === 'Created') id = r.id;
      }
      if (!id) throw new Error('The provider was not saved.');
      const t = await query({ type: 'TestProvider', provider_id: id }, 'ProviderTest');
      const ok = reachable(t.provider);
      setResult(
        ok
          ? {
              ok,
              text:
                kind() === 'OLLAMA'
                  ? `Ollama answered with ${plural(t.provider.models.length, 'installed model')}. Local runs cost nothing and work offline.`
                  : `Connected${t.provider.models.length ? ` · ${plural(t.provider.models.length, 'model')}` : ''}. The key is saved in your system keychain.`,
            }
          : { ok, text: t.message || 'The provider did not answer.' },
      );
    } catch (e) {
      setResult({ ok: false, text: e instanceof Error ? e.message : String(e) });
    } finally {
      setBusy(false);
    }
  }

  return (
    <>
      <StepHead title="Connect a model provider">Agents think with the models you connect. You can give each employee a different model later.</StepHead>
      <fieldset class="onb-cards">
        <legend class="visually-hidden">Provider</legend>
        <For each={PROVIDERS}>
          {(p) => (
            <ChoiceCard
              name="provider"
              checked={kind() === p.kind}
              onPick={() => setKind(p.kind)}
              title={p.name}
              rec={p.rec}
              status={
                <Show when={reachable(existing(p.kind))}>
                  <Tag tone="done" size="sm">
                    {existing(p.kind)!.status === 'FOUND' ? 'Found' : 'Connected'}
                  </Tag>
                </Show>
              }
            >
              {p.desc}
            </ChoiceCard>
          )}
        </For>
      </fieldset>

      <div class="onb-connect">
        <Show when={needsUrl()}>
          <label for="prov-url" class="onb-label">
            {kind() === 'OLLAMA' ? 'Local endpoint' : 'Server address'}
          </label>
          <TextInput id="prov-url" mono value={url()} placeholder={kind() === 'OLLAMA' ? OLLAMA_URL : 'https://my-server.example/v1'} onInput={(e) => setUrl(e.currentTarget.value)} />
        </Show>
        <Show when={needsKey()}>
          <label for="api-key" class="onb-label">
            {meta().keyLabel}
            <Show when={current()?.key_ref}>
              <span class="onb-muted"> · a key is already saved; paste a new one to replace it</span>
            </Show>
          </label>
        </Show>
        <div class="onb-connect__row">
          <Show when={needsKey()}>
            <TextInput
              id="api-key"
              type="password"
              mono
              autocomplete="off"
              spellcheck={false}
              value={key()}
              placeholder={kind() === 'OPENROUTER' ? 'sk-or-…' : kind() === 'ANTHROPIC' ? 'sk-ant-…' : 'Key, if the server needs one'}
              onInput={(e) => setKey(e.currentTarget.value)}
              onKeyDown={(e) => e.key === 'Enter' && void test()}
            />
          </Show>
          <Button busy={busy()} onClick={() => void test()}>
            {kind() === 'OLLAMA' ? 'Look for models' : 'Test connection'}
          </Button>
        </div>
        <Show when={result()}>
          {(r) => (
            <span class="onb-result" data-ok={r().ok ? 'true' : 'false'} role={r().ok ? 'status' : 'alert'}>
              <Icon name={r().ok ? 'info' : 'warning'} size={16} />
              {r().text}
            </span>
          )}
        </Show>
      </div>

      <div class="onb-keynote">
        <Icon name="lock" size={16} />
        <p>Keys live in macOS Keychain or Windows Credential Manager — never in project files, logs or the office database. Agents’ build and test commands never see them.</p>
      </div>
      <LinkButton muted class="onb-skip" onClick={() => props.onSkip()}>
        I’ll connect a provider later in Settings
      </LinkButton>
    </>
  );
}

// ---- Step 2: the workspace ---------------------------------------------------------------------

function WorkspacePicker(props: {
  path: string | null;
  check: WorkspaceCheck | null;
  checking: boolean;
  error: string | null;
  onPick: (path: string) => void;
  onCheck: (c: WorkspaceCheck) => void;
}) {
  const [typed, setTyped] = createSignal(props.path ?? '');
  const [initing, setIniting] = createSignal(false);
  const lines = () => (props.check ? workspaceChecks(props.check, slugOf(props.check.path.split(/[\\/]/).pop() ?? '')) : []);
  const sub = () => {
    const c = props.check;
    if (props.checking) return 'Checking the folder…';
    if (!c) return 'Choose the folder agents may work in.';
    if (!c.exists) return 'Not found';
    if (c.is_repo) return c.branch ? `Git repository · branch ${c.branch}` : 'Git repository';
    return 'Folder · not a Git repository yet';
  };

  async function choose() {
    const p = await pickFolder('Choose the workspace folder', props.path ?? undefined);
    if (p) {
      setTyped(p);
      props.onPick(p);
    }
  }

  async function initGit() {
    if (!props.check) return;
    setIniting(true);
    try {
      const r = await query({ type: 'InitGitRepo', path: props.check.path }, 'Workspace');
      props.onCheck(r.check);
      toast({ text: 'Initialized Git in the workspace.', tone: 'success' });
    } catch (e) {
      toastError(e, 'Could not initialize Git');
    } finally {
      setIniting(false);
    }
  }

  return (
    <>
      <div class="onb-folder">
        <span class="onb-folder__icon" aria-hidden="true">
          <Icon name="folder" size={20} />
        </span>
        <Show
          when={canPickPaths()}
          fallback={
            <form
              class="onb-folder__typed"
              onSubmit={(e) => {
                e.preventDefault();
                if (typed().trim()) props.onPick(typed().trim());
              }}
            >
              <label for="ws-path" class="onb-label">
                Folder path
              </label>
              <span class="onb-connect__row">
                <TextInput id="ws-path" mono value={typed()} placeholder={'C:\\Projects\\task-saas'} aria-describedby="ws-sub" onInput={(e) => setTyped(e.currentTarget.value)} />
                <Button type="submit" busy={props.checking}>
                  Check folder
                </Button>
              </span>
              <span id="ws-sub" class="onb-muted">
                {sub()}
              </span>
            </form>
          }
        >
          <span class="onb-folder__text">
            <span class="onb-folder__path">{props.check?.path ?? props.path ?? 'No folder chosen'}</span>
            <span class="onb-muted">{sub()}</span>
          </span>
          <Button busy={props.checking} onClick={() => void choose()}>
            Choose folder…
          </Button>
        </Show>
      </div>
      <Show when={props.error}>
        <Notice tone="error" title="That folder could not be checked">
          {props.error}
        </Notice>
      </Show>
      <Show when={lines().length}>
        <ul class="onb-checks">
          <For each={lines()}>
            {(l) => (
              <li data-tone={l.tone}>
                <CheckGlyph tone={l.tone} />
                <span class="onb-checks__text">
                  <span>{l.title}</span>
                  <span>{l.desc}</span>
                </span>
                <Show when={l.id === 'git' && props.check && !props.check.is_repo}>
                  <Button size="sm" busy={initing()} onClick={() => void initGit()}>
                    Initialize Git here
                  </Button>
                </Show>
                <Show when={l.id === 'git' && props.check?.is_repo && !props.check.has_commits}>
                  <Button size="sm" busy={props.checking} onClick={() => props.check && props.onPick(props.check.path)}>
                    Check again
                  </Button>
                </Show>
              </li>
            )}
          </For>
        </ul>
      </Show>
    </>
  );
}

function CheckGlyph(props: { tone: 'ok' | 'warn' | 'error' }) {
  return (
    <svg width="18" height="18" viewBox="0 0 16 16" aria-hidden="true" class="onb-glyph" data-tone={props.tone}>
      <circle cx="8" cy="8" r="7" />
      <Show when={props.tone === 'ok'} fallback={<path d="M8 4.6v4.2M8 11.2h.01" />}>
        <path d="M4.8 8.2 7 10.3 11.2 6" />
      </Show>
    </svg>
  );
}

// ---- Step 3: an imported preset ----------------------------------------------------------------

function PresetPicker(props: { preset: ImportedPreset | null; onPick: (p: ImportedPreset | null) => void }) {
  const [error, setError] = createSignal<string | null>(null);
  let input!: HTMLInputElement;
  const parsed = () => (props.preset?.json ? presetSeats(props.preset.json) : null);

  async function read(file: File | undefined) {
    if (!file) return;
    setError(null);
    try {
      const text = await file.text();
      const p = presetSeats(text);
      if (!p) {
        setError('That file is not a team preset. Export one from Team → Export preset.');
        return;
      }
      props.onPick({ name: p.name, path: null, json: text });
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  }

  return (
    <div class="onb-preset">
      <input ref={input} type="file" accept=".json,application/json" class="visually-hidden" tabIndex={-1} aria-hidden="true" onChange={(e) => void read(e.currentTarget.files?.[0])} />
      <Button icon="upload" onClick={() => input.click()}>
        {props.preset ? 'Choose another preset' : 'Choose a preset file…'}
      </Button>
      <span class="onb-muted">
        {parsed() ? `${parsed()!.name} · ${seatCount(parsed()!.seats.length)}` : (error() ?? 'A .office-team.json file exported from another project.')}
      </span>
    </div>
  );
}

function BlockedList() {
  const s = useSettings();
  const shown = () => {
    const deny = (s.data()?.policy ?? []).filter((r) => r.tier === 'DENY').map((r) => r.pattern);
    const preferred = ['sudo', 'curl | bash', 'ssh', 'git push --force'].filter((p) => deny.includes(p));
    if (preferred.length >= 2) return preferred;
    return deny.length ? deny.slice(0, 4) : ['sudo', 'curl | bash', 'ssh', 'git push --force'];
  };
  return (
    <For each={shown()}>
      {(p, i) => (
        <>
          {i() > 0 ? ', ' : ''}
          <code class="onb-code">{p}</code>
        </>
      )}
    </For>
  );
}
