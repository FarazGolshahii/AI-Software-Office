// Settings (plan P2.18, Settings artboard): eight anchored sections bound to the app settings,
// the open project's settings, the model providers and the command policy. Every control saves
// as you change it; a failed save puts the old value back and says why. `#/settings#policy`
// scrolls to a section (alerts link there).

import { useLocation, useNavigate } from '@solidjs/router';
import { createEffect, createMemo, createSignal, For, on, onCleanup, onMount, Show, type JSX } from 'solid-js';
import { WaitForOffice } from '../../components/shell/Wait';
import { hashHref, ROUTES, useOverlays } from '../../components/shell/nav';
import { Button, IconButton, LinkButton } from '../../components/ui/Button';
import { Notice, Skeleton, Tag } from '../../components/ui/Feedback';
import { TextInput } from '../../components/ui/Field';
import { ConfirmDialog, Popover } from '../../components/ui/Overlay';
import { Stepper, Switch } from '../../components/ui/Selection';
import { plural } from '../../lib/format';
import { canPickPaths, canQuitService, copyText, quitService, revealPath } from '../../lib/native';
import type { AppSettings, AppSettingsPatch, CommandPolicyRule, PolicyTier, ProjectSettings, ProjectSettingsPatch, Provider, ProviderKind } from '../../protocol';
import { loadSettings, patchSettings, useSettings } from '../../stores/catalog';
import { conn, now, office, query, request } from '../../stores/office';
import { reducedMotion, toast, toastError } from '../../stores/ui';
import {
  days,
  isReachable,
  OLLAMA_URL,
  patternError,
  policyCards,
  pricingLine,
  PROVIDER_TITLE,
  providerLine,
  providerPill,
  providerRows,
  RETENTION_CHOICES,
  seconds,
  SECTIONS,
  sectionFromHash,
  serviceLine,
  standingLine,
  TIER_LABEL,
  TIMEOUT_CHOICES,
  withCurrent,
  type PolicyCard,
  type ProviderRow,
  type SectionId,
} from './model';
import './settings.css';

const REGISTRIES = ['registry.npmjs.org', 'crates.io', 'pypi.org'];

export default function Settings() {
  return (
    <WaitForOffice>
      <SettingsPage />
    </WaitForOffice>
  );
}

type AppKey = 'max_active_streams' | 'max_build_runners' | 'subprocess_timeout_s' | 'redact_secrets' | 'tool_log_retention_days' | 'keep_working_on_close';
type ProjectKey = 'merge_after_qa' | 'snapshot_each_turn' | 'max_rework_cycles';

function SettingsPage() {
  const location = useLocation();
  const navigate = useNavigate();
  const bundle = useSettings();
  const app = () => bundle.data()?.settings ?? null;

  // ---- Navigation: anchors inside the hash route, and a scroll spy for aria-current.
  const [active, setActive] = createSignal<SectionId>('models');
  const jump = (id: SectionId, smooth: boolean) => {
    const el = document.getElementById(id);
    if (!el) return;
    el.scrollIntoView({ block: 'start', behavior: smooth && !reducedMotion() ? 'smooth' : 'auto' });
    el.focus({ preventScroll: true });
    setActive(id);
  };
  createEffect(
    on(
      () => location.hash,
      (h) => {
        const id = sectionFromHash(h);
        if (id) requestAnimationFrame(() => jump(id, true));
      },
    ),
  );
  onMount(() => {
    const seen = new Set<string>();
    const io = new IntersectionObserver(
      (entries) => {
        for (const e of entries) {
          if (e.isIntersecting) seen.add(e.target.id);
          else seen.delete(e.target.id);
        }
        const first = SECTIONS.find((s) => seen.has(s.id));
        if (first) setActive(first.id);
      },
      { rootMargin: '-80px 0px -55% 0px' },
    );
    for (const s of SECTIONS) {
      const el = document.getElementById(s.id);
      if (el) io.observe(el);
    }
    onCleanup(() => io.disconnect());
  });

  // ---- Saving app settings: optimistic, rolled back on failure.
  async function saveApp<K extends AppKey>(key: K, value: AppSettings[K], done?: string) {
    const before = app();
    if (!before) return;
    const old = before[key];
    patchSettings((s) => ({ ...s, settings: { ...s.settings, [key]: value } }));
    try {
      await request({ type: 'UpdateSettings', app: { [key]: value } as AppSettingsPatch });
      if (done) toast({ text: done, tone: 'success' });
    } catch (e) {
      patchSettings((s) => ({ ...s, settings: { ...s.settings, [key]: old } }));
      toastError(e, 'Could not save the setting');
    }
  }

  // ---- Saving project settings: shown at once, confirmed by `ProjectSettingsUpdated`.
  const [pending, setPending] = createSignal<Partial<Pick<ProjectSettings, ProjectKey>>>({});
  const projectValue = <K extends ProjectKey>(key: K, fallback: ProjectSettings[K]): ProjectSettings[K] =>
    (pending()[key] as ProjectSettings[K] | undefined) ?? office.settings?.[key] ?? fallback;
  async function saveProject<K extends ProjectKey>(key: K, value: ProjectSettings[K], done?: string) {
    const p = office.project;
    if (!p) return;
    setPending((x) => ({ ...x, [key]: value }));
    try {
      await request({ type: 'UpdateSettings', project: { project_id: p.id, [key]: value } as ProjectSettingsPatch });
      if (done) toast({ text: done, tone: 'success' });
    } catch (e) {
      toastError(e, 'Could not save the setting');
    } finally {
      setPending((x) => {
        const next = { ...x };
        delete next[key];
        return next;
      });
    }
  }

  const noProject = () => !office.project;
  const projectHint = () => (noProject() ? ' Open a project to change this.' : '');

  return (
    <div class="settings">
      <nav class="settings-nav" aria-label="Settings sections">
        <h1 class="settings-nav__title">Settings</h1>
        <For each={SECTIONS}>
          {(s) => (
            <a
              href={`${hashHref(ROUTES.settings)}#${s.id}`}
              class="settings-nav__link"
              aria-current={active() === s.id ? 'location' : undefined}
              onClick={(e) => {
                e.preventDefault();
                navigate(`${ROUTES.settings}#${s.id}`, { replace: true, scroll: false });
                jump(s.id, true);
              }}
            >
              {s.title}
            </a>
          )}
        </For>
      </nav>

      <div class="settings-main">
        <Show when={bundle.error() && !bundle.data()}>
          <Notice
            tone="error"
            title="Settings did not load"
            action={
              <Button size="sm" onClick={() => void bundle.reload().catch(() => undefined)}>
                Try again
              </Button>
            }
          >
            {bundle.error()}
          </Notice>
        </Show>

        {/* 1. Model providers */}
        <Section id="models">
          <For each={providerRows(Object.values(office.providers))}>{(r) => <ProviderRowView row={r} />}</For>
          <Row title="Pricing table" desc="Used to turn tokens into dollars on every call. You can edit any row.">
            <Show when={bundle.data()} fallback={<Skeleton width="120px" height="14px" />}>
              {(b) => <span class="set-value">{pricingLine(b().pricing, now())}</span>}
            </Show>
            <PricingButton />
          </Row>
        </Section>

        {/* 2. Concurrency */}
        <Section id="limits">
          <Row
            id="r-streams"
            title="Agents streaming at once"
            desc={`Others wait for a free slot. They show as Waiting on the floor.${office.daemon ? ` ${plural(office.daemon.active_streams, 'stream')} open now.` : ''}`}
          >
            <Show when={app()} fallback={<Skeleton width="104px" height="32px" />}>
              {(a) => <Stepper value={a().max_active_streams} min={1} max={8} label="Agents streaming at once" onChange={(v) => void saveApp('max_active_streams', v)} />}
            </Show>
          </Row>
          <Row
            id="r-runners"
            title="Build and test runners at once"
            desc={`Keeps parallel compiles from thrashing your disk and CPU. ${office.sandbox.runners_busy} of ${office.sandbox.runners_max} busy now.`}
          >
            <Show when={app()} fallback={<Skeleton width="104px" height="32px" />}>
              {(a) => <Stepper value={a().max_build_runners} min={1} max={4} label="Build and test runners at once" onChange={(v) => void saveApp('max_build_runners', v)} />}
            </Show>
          </Row>
        </Section>

        {/* 3. Sandbox */}
        <Section id="sandbox">
          <Row
            title="Run commands in containers"
            desc={
              office.sandbox.docker_available
                ? 'Docker found. One throwaway container per command, no network unless an install is approved.'
                : 'Docker was not found. Commands run as a restricted process in the workspace; install Docker Desktop to use throwaway containers.'
            }
          >
            <Tag tone={office.sandbox.docker_available ? 'done' : 'neutral'}>{office.sandbox.docker_available ? 'Docker found' : 'Restricted process'}</Tag>
          </Row>
          <Row title="Container limits" desc="Per command">
            <span class="set-value">1 GB · 2 CPUs · 256 processes</span>
          </Row>
          <Row
            title="Time limit per command"
            desc="Without Docker, commands run as a restricted process with an empty environment; the whole process tree is killed at this limit."
          >
            <Show when={app()} fallback={<Skeleton width="96px" height="32px" />}>
              {(a) => (
                <select
                  class="select set-select"
                  aria-label="Time limit per command"
                  value={a().subprocess_timeout_s}
                  onChange={(e) => void saveApp('subprocess_timeout_s', Number(e.currentTarget.value))}
                >
                  <For each={withCurrent(TIMEOUT_CHOICES, a().subprocess_timeout_s)}>{(s) => <option value={s}>{`${seconds(s)} limit`}</option>}</For>
                </select>
              )}
            </Show>
          </Row>
          <Row title="Registries open during approved installs" desc="Everything else stays unreachable.">
            <span class="set-chips">
              <For each={REGISTRIES}>{(r) => <span class="set-chip">{r}</span>}</For>
            </span>
          </Row>
        </Section>

        {/* 4. Command policy */}
        <Section id="policy" flush>
          <PolicySection />
        </Section>

        {/* 5. Git safety */}
        <Section id="git">
          <Row title="Integration branch" desc="Finished tasks land here for you to review and merge.">
            <span class="set-value">{office.project ? `ai-office/${office.project.slug}` : 'ai-office/<project>'}</span>
          </Row>
          <Row title="Task branches" desc="One short-lived branch per task.">
            <span class="set-value">ai-office/task-&lt;id&gt;</span>
          </Row>
          <Row id="r-merge" title="Merge into the integration branch after QA passes" desc={`Off means every task waits for you.${projectHint()}`}>
            <Switch
              checked={projectValue('merge_after_qa', true)}
              disabled={noProject()}
              labelledBy="r-merge"
              onChange={(v) => void saveProject('merge_after_qa', v, v ? 'Tasks merge after QA passes.' : 'Every task now waits for you before it merges.')}
            />
          </Row>
          <Row id="r-undo" title="Snapshot before every agent turn" desc={`Powers Undo last agent turn on every desk.${projectHint()}`}>
            <Switch
              checked={projectValue('snapshot_each_turn', true)}
              disabled={noProject()}
              labelledBy="r-undo"
              onChange={(v) => void saveProject('snapshot_each_turn', v, v ? undefined : 'Turns are no longer snapshotted; Undo last turn is off.')}
            />
          </Row>
        </Section>

        {/* 6. Loops and recovery */}
        <Section id="recovery">
          <Row id="r-rework" title="Stop a rework loop after" desc={`The task is blocked and comes to you with the defect history.${projectHint()}`}>
            <Show when={!noProject()} fallback={<span class="set-value">3 rounds</span>}>
              <Stepper
                value={projectValue('max_rework_cycles', 3)}
                min={1}
                max={10}
                label="Rework rounds"
                onChange={(v) => void saveProject('max_rework_cycles', v)}
              />
            </Show>
          </Row>
          <Row title="Provider errors and stalls" desc="Retry with backoff, then switch to the employee’s fallback model.">
            <span class="set-value">1 s · 2 s · 4 s</span>
          </Row>
          <Row title="Low disk space" desc="Everyone pauses before a write could fail mid-stream.">
            <span class="set-value">&lt; 500 MB</span>
          </Row>
          <Row title="After a crash" desc="Running tasks restart from their last checkpoint; dirty work waits for your review.">
            <Tag>Automatic</Tag>
          </Row>
        </Section>

        {/* 7. Data and privacy */}
        <Section id="data">
          <Row title="Office data" desc="Projects, ledger, history and the code index.">
            <Show when={app()} fallback={<Skeleton width="140px" height="14px" />}>
              {(a) => (
                <>
                  <span class="set-value set-value--path" title={a().data_dir}>
                    {a().data_dir}
                  </span>
                  <Show
                    when={canPickPaths()}
                    fallback={
                      <Button size="sm" onClick={() => void copyText(a().data_dir).then((ok) => toast(ok ? 'Copied the folder path.' : 'Could not copy the path.'))}>
                        Copy path
                      </Button>
                    }
                  >
                    <Button size="sm" onClick={() => void revealPath(a().data_dir).catch((e) => toastError(e, 'Could not open the folder'))}>
                      Show folder
                    </Button>
                  </Show>
                </>
              )}
            </Show>
          </Row>
          <Row id="r-redact" title="Hide secrets in streams and logs" desc="Anything that looks like a key or token is masked before it is shown or stored.">
            <Show when={app()} fallback={<Skeleton width="40px" height="24px" />}>
              {(a) => (
                <Switch
                  checked={a().redact_secrets}
                  labelledBy="r-redact"
                  onChange={(v) => void saveApp('redact_secrets', v, v ? undefined : 'Secrets now show unmasked in streams and logs.')}
                />
              )}
            </Show>
          </Row>
          <Row title="Raw tool output" desc="Deleted after this long. Handoffs, costs and library docs are kept.">
            <Show when={app()} fallback={<Skeleton width="96px" height="32px" />}>
              {(a) => (
                <select
                  class="select set-select"
                  aria-label="Keep raw tool output for"
                  value={a().tool_log_retention_days}
                  onChange={(e) => void saveApp('tool_log_retention_days', Number(e.currentTarget.value))}
                >
                  <For each={withCurrent(RETENTION_CHOICES, a().tool_log_retention_days)}>{(d) => <option value={d}>{days(d)}</option>}</For>
                </select>
              )}
            </Show>
          </Row>
        </Section>

        {/* 8. Background office */}
        <Section id="daemon">
          <Row id="r-bg" title="Keep working after I close the window" desc="Agents pause on their own when they need you, and you get a notification.">
            <Show when={app()} fallback={<Skeleton width="40px" height="24px" />}>
              {(a) => <Switch checked={a().keep_working_on_close} labelledBy="r-bg" onChange={(v) => void saveApp('keep_working_on_close', v)} />}
            </Show>
          </Row>
          <ServiceRow />
          <Row title="Phone companion" desc="Watch the floor and approve gates from your phone over your own network.">
            <Button size="sm" disabled>
              Coming later
            </Button>
          </Row>
        </Section>
      </div>
    </div>
  );
}

// ---- Layout pieces ---------------------------------------------------------------------------

function Section(props: { id: SectionId; flush?: boolean; children: JSX.Element }) {
  const meta = SECTIONS.find((s) => s.id === props.id)!;
  return (
    <section id={props.id} class="set-section" aria-labelledby={`${props.id}-h`} tabIndex={-1}>
      <header class="set-section__head">
        <h2 id={`${props.id}-h`}>{meta.title}</h2>
        <p>{meta.desc}</p>
      </header>
      <div class={props.flush ? 'set-section__flush' : 'set-rows'}>{props.children}</div>
    </section>
  );
}

function Row(props: { id?: string; title: JSX.Element; desc?: JSX.Element; children?: JSX.Element; below?: JSX.Element }) {
  return (
    <div class="set-row">
      <div class="set-row__main">
        <span class="set-row__text">
          <span id={props.id} class="set-row__title">
            {props.title}
          </span>
          <Show when={props.desc}>
            <span class="set-row__desc">{props.desc}</span>
          </Show>
        </span>
        <span class="set-row__control">{props.children}</span>
      </div>
      {props.below}
    </div>
  );
}

function PricingButton() {
  const overlays = useOverlays();
  return (
    <Button size="sm" onClick={() => overlays.openDialog('pricing')}>
      Update prices
    </Button>
  );
}

// ---- Providers -------------------------------------------------------------------------------

function ProviderRowView(props: { row: ProviderRow }) {
  const p = () => props.row.provider;
  const kind = () => props.row.kind;
  const title = () => `${PROVIDER_TITLE[kind()]}${props.row.several && p() ? ` · ${p()!.id}` : ''}`;
  const pill = () => providerPill(p()?.status ?? null);
  const [form, setForm] = createSignal(false);
  const [testing, setTesting] = createSignal(false);
  const [models, setModels] = createSignal<HTMLElement | null>(null);
  const rowId = () => `prov-${kind().toLowerCase()}-${p()?.id ?? 'new'}`;

  async function test() {
    const pr = p();
    if (!pr) return;
    setTesting(true);
    try {
      await testProvider(pr.id, title());
    } finally {
      setTesting(false);
    }
  }

  return (
    <Row
      id={rowId()}
      title={title()}
      desc={providerLine(kind(), p(), now())}
      below={
        <Show when={form()}>
          <ConnectForm kind={kind()} provider={p()} title={title()} labelledBy={rowId()} onClose={() => setForm(false)} />
        </Show>
      }
    >
      <Tag tone={pill().tone}>{pill().label}</Tag>
      <Show
        when={kind() !== 'OLLAMA'}
        fallback={
          <>
            <Show when={isReachable(p()) && p()!.models.length}>
              <Button size="sm" onClick={(e) => setModels(models() ? null : e.currentTarget)} aria-expanded={models() ? 'true' : 'false'}>
                Show models
              </Button>
            </Show>
            <Show when={p()} fallback={<Button size="sm" onClick={() => setForm(true)}>Look for Ollama</Button>}>
              <Button size="sm" busy={testing()} onClick={() => void test()}>
                Look again
              </Button>
              <IconButton icon="edit" label="Change the Ollama address" onClick={() => setForm((v) => !v)} />
            </Show>
          </>
        }
      >
        <Show when={p()} fallback={<Button size="sm" onClick={() => setForm((v) => !v)} aria-expanded={form() ? 'true' : 'false'}>Connect</Button>}>
          <Button size="sm" busy={testing()} onClick={() => void test()}>
            {p()!.status === 'ERROR' ? 'Test again' : 'Test'}
          </Button>
          <Button size="sm" variant="ghost" onClick={() => setForm((v) => !v)} aria-expanded={form() ? 'true' : 'false'}>
            Change key
          </Button>
        </Show>
      </Show>
      <Show when={models()}>
        {(anchor) => (
          <Popover anchor={anchor()} label="Local models found" onClose={() => setModels(null)} placement="bottom-end" width={300}>
            <div class="set-models">
              <span class="menu-label">Found on this computer</span>
              <ul>
                <For each={p()?.models ?? []}>{(m) => <li class="set-value">{m.startsWith('ollama/') ? m : `ollama/${m}`}</li>}</For>
              </ul>
              <p>Every model here is offered on the Model step when you hire, at no cost. Pull more with ollama pull, then look again.</p>
            </div>
          </Popover>
        )}
      </Show>
    </Row>
  );
}

async function testProvider(id: string, title: string): Promise<boolean> {
  try {
    const r = await query({ type: 'TestProvider', provider_id: id }, 'ProviderTest');
    const ok = r.provider.status === 'CONNECTED' || r.provider.status === 'FOUND';
    toast({ text: ok ? `${title}: ${r.message} · ${Math.round(r.latency_ms)} ms` : `${title}: ${r.message}`, tone: ok ? 'success' : 'error' });
    return ok;
  } catch (e) {
    toastError(e, `Could not test ${title}`);
    return false;
  }
}

function ConnectForm(props: { kind: ProviderKind; provider: Provider | null; title: string; labelledBy: string; onClose: () => void }) {
  const needsKey = props.kind !== 'OLLAMA';
  const needsUrl = props.kind === 'OPENAI_COMPATIBLE' || props.kind === 'OLLAMA';
  const [key, setKey] = createSignal('');
  const [url, setUrl] = createSignal(props.provider?.base_url ?? (props.kind === 'OLLAMA' ? OLLAMA_URL : ''));
  const [busy, setBusy] = createSignal(false);
  const [tried, setTried] = createSignal(false);
  const keyError = () => (needsKey && !key().trim() ? (props.provider?.key_ref ? 'Paste the new key.' : 'Paste your API key.') : null);
  const urlError = () => {
    if (!needsUrl) return null;
    const u = url().trim();
    if (!u) return 'Enter the server address.';
    if (!/^https?:\/\/\S+$/i.test(u)) return 'Start the address with http:// or https://.';
    return null;
  };
  const keyId = `${props.labelledBy}-key`;
  const urlId = `${props.labelledBy}-url`;

  async function save() {
    setTried(true);
    if (keyError() || urlError()) return;
    setBusy(true);
    try {
      const r = await request({
        type: 'SaveProviderKey',
        kind: props.kind,
        provider_id: props.provider?.id ?? null,
        base_url: needsUrl ? url().trim() : null,
        api_key: needsKey ? key().trim() : null,
      });
      // The key now lives in the keychain; drop the copy in this form.
      setKey('');
      const id = r && r.kind === 'Created' ? r.id : props.provider?.id;
      if (id) await testProvider(id, props.title);
      props.onClose();
    } catch (e) {
      toastError(e, needsKey ? 'Could not save the key' : 'Could not save the address');
    } finally {
      setBusy(false);
    }
  }

  return (
    <form
      class="set-connect"
      aria-labelledby={props.labelledBy}
      onSubmit={(e) => {
        e.preventDefault();
        void save();
      }}
    >
      <Show when={needsUrl}>
        <div class="field">
          <label class="field__label" for={urlId}>
            Server address
          </label>
          <TextInput
            id={urlId}
            mono
            value={url()}
            placeholder={props.kind === 'OLLAMA' ? OLLAMA_URL : 'https://my-server.example/v1'}
            invalid={tried() && !!urlError()}
            aria-describedby={tried() && urlError() ? `${urlId}-err` : undefined}
            onInput={(e) => setUrl(e.currentTarget.value)}
          />
          <Show when={tried() && urlError()}>
            <span id={`${urlId}-err`} class="field__error" role="alert">
              {urlError()}
            </span>
          </Show>
        </div>
      </Show>
      <Show when={needsKey}>
        <div class="field">
          <label class="field__label" for={keyId}>
            {props.provider?.key_ref ? 'New API key' : 'API key'}
          </label>
          <TextInput
            id={keyId}
            type="password"
            mono
            autocomplete="off"
            spellcheck={false}
            value={key()}
            placeholder={props.kind === 'OPENROUTER' ? 'sk-or-…' : props.kind === 'ANTHROPIC' ? 'sk-ant-…' : 'Key, if the server needs one'}
            invalid={tried() && !!keyError()}
            aria-describedby={tried() && keyError() ? `${keyId}-err` : `${keyId}-hint`}
            onInput={(e) => setKey(e.currentTarget.value)}
          />
          <Show
            when={tried() && keyError()}
            fallback={
              <span id={`${keyId}-hint`} class="field__hint">
                Goes straight to your system keychain. The office keeps only its name.
              </span>
            }
          >
            <span id={`${keyId}-err`} class="field__error" role="alert">
              {keyError()}
            </span>
          </Show>
        </div>
      </Show>
      <div class="set-connect__actions">
        <Button size="sm" variant="ghost" onClick={() => props.onClose()}>
          Cancel
        </Button>
        <Button size="sm" variant="primary" type="submit" busy={busy()}>
          {needsKey ? 'Save and test' : 'Save and look'}
        </Button>
      </div>
    </form>
  );
}

// ---- Command policy --------------------------------------------------------------------------

function PolicySection() {
  const bundle = useSettings();
  const rules = () => bundle.data()?.policy ?? null;
  const cards = createMemo(() => policyCards(rules() ?? []));
  const standing = () => (bundle.data()?.standing ?? []).filter((s) => !office.project || s.project_id === office.project.id);

  async function add(tier: PolicyTier, pattern: string): Promise<boolean> {
    try {
      await request({ type: 'UpdateSettings', app: { policy_add: [{ tier, pattern }] } });
      await loadSettings(true);
      return true;
    } catch (e) {
      toastError(e, 'Could not add the command');
      return false;
    }
  }

  async function remove(rule: CommandPolicyRule) {
    try {
      await request({ type: 'UpdateSettings', app: { policy_remove: [rule.id] } });
      patchSettings((s) => ({ ...s, policy: s.policy.filter((r) => r.id !== rule.id) }));
      toast({
        text: `Removed ${rule.pattern} from “${TIER_LABEL[rule.tier]}”.`,
        undo: () => void add(rule.tier, rule.pattern),
      });
    } catch (e) {
      toastError(e, 'Could not remove the command');
    }
  }

  return (
    <Show when={rules()} fallback={<div class="set-policy"><Skeleton height="120px" /><Skeleton height="120px" /><Skeleton height="120px" /></div>}>
      <div class="set-policy">
        <For each={cards()}>{(c) => <PolicyCardView card={c} all={rules() ?? []} onAdd={add} onRemove={remove} />}</For>
      </div>
      <p class="set-policy__note">
        Pipes, subshells and redirects are parsed first: if any part of a chained command is blocked, nothing runs and Sam logs a security alert.
      </p>
      <Show when={standing().length}>
        <div class="set-standing">
          <h3 class="set-standing__title">Standing approvals{office.project ? ` on ${office.project.name}` : ''}</h3>
          <ul>
            <For each={standing()}>{(s) => <li>{standingLine(s)}</li>}</For>
          </ul>
          <p class="set-policy__note" style={{ padding: 0 }}>
            Added when you choose Always on an approval. They apply to this project only.
          </p>
        </div>
      </Show>
    </Show>
  );
}

function PolicyCardView(props: {
  card: PolicyCard;
  all: readonly CommandPolicyRule[];
  onAdd: (tier: PolicyTier, pattern: string) => Promise<boolean>;
  onRemove: (rule: CommandPolicyRule) => Promise<void>;
}) {
  const [adding, setAdding] = createSignal(false);
  const [text, setText] = createSignal('');
  const [busy, setBusy] = createSignal(false);
  const [tried, setTried] = createSignal(false);
  const error = () => patternError(text(), props.card.tier, props.all);
  const inputId = `policy-add-${props.card.tier.toLowerCase()}`;
  const headId = `policy-${props.card.tier.toLowerCase()}`;
  let input: HTMLInputElement | undefined;

  async function submit() {
    setTried(true);
    if (error()) return;
    setBusy(true);
    const ok = await props.onAdd(props.card.tier, text().trim().replace(/\s+/g, ' '));
    setBusy(false);
    if (ok) {
      toast({ text: `Added ${text().trim()} to “${props.card.label}”.`, tone: 'success' });
      setText('');
      setTried(false);
      input?.focus();
    }
  }

  return (
    <div class="set-policy__card" data-tier={props.card.tier} role="group" aria-labelledby={headId}>
      <span class="set-policy__head">
        <span id={headId} class="set-policy__label">
          <span class="set-policy__dot" aria-hidden="true" />
          {props.card.label}
        </span>
        <Show when={props.card.locked}>
          <span class="set-policy__locked">Locked</span>
        </Show>
      </span>
      <span class="set-policy__desc">{props.card.desc}</span>
      <ul class="set-policy__cmds" aria-label={`${props.card.label} commands`}>
        <For each={props.card.rules} fallback={<li class="set-policy__empty">None yet</li>}>
          {(r) => (
            <li class="set-policy__cmd">
              <span>{r.pattern}</span>
              <Show when={!r.locked && !props.card.locked}>
                <button type="button" class="set-policy__remove" aria-label={`Remove ${r.pattern}`} title={`Remove ${r.pattern}`} onClick={() => void props.onRemove(r)}>
                  ×
                </button>
              </Show>
            </li>
          )}
        </For>
      </ul>
      <Show when={!props.card.locked}>
        <Show
          when={adding()}
          fallback={
            <LinkButton
              class="set-policy__add"
              onClick={() => {
                setAdding(true);
                queueMicrotask(() => input?.focus());
              }}
            >
              + Add a command
            </LinkButton>
          }
        >
          <form
            class="set-policy__form"
            onSubmit={(e) => {
              e.preventDefault();
              void submit();
            }}
          >
            <label for={inputId} class="visually-hidden">
              Command to add to {props.card.label}
            </label>
            <TextInput
              id={inputId}
              ref={input}
              mono
              value={text()}
              placeholder={props.card.tier === 'ALLOW' ? 'npm run lint' : 'docker compose up'}
              invalid={tried() && !!error()}
              aria-describedby={tried() && error() ? `${inputId}-err` : undefined}
              onInput={(e) => setText(e.currentTarget.value)}
              onKeyDown={(e) => {
                if (e.key === 'Escape') {
                  e.stopPropagation();
                  setAdding(false);
                  setText('');
                  setTried(false);
                }
              }}
            />
            <Button size="sm" type="submit" busy={busy()}>
              Add
            </Button>
            <Show when={tried() && error()}>
              <span id={`${inputId}-err`} class="field__error" role="alert">
                {error()}
              </span>
            </Show>
          </form>
        </Show>
      </Show>
    </div>
  );
}

// ---- The service -------------------------------------------------------------------------------

function ServiceRow() {
  const [confirm, setConfirm] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  const live = () => conn().status === 'open';
  const status = () => (live() ? { label: 'Running', tone: 'done' as const } : conn().status === 'reconnecting' || conn().status === 'connecting' ? { label: 'Reconnecting', tone: 'waiting' as const } : { label: 'Not reachable', tone: 'error' as const });

  async function quit() {
    setBusy(true);
    try {
      await quitService();
      toast({ text: 'The office service is stopping. It starts again the next time you open the app.' });
      setConfirm(false);
    } catch (e) {
      toastError(e, 'Could not stop the service');
    } finally {
      setBusy(false);
    }
  }

  return (
    <Row title="Office service" desc={live() ? serviceLine(office.daemon, now()) : 'The window is trying to reach the service.'}>
      <Tag tone={status().tone}>{status().label}</Tag>
      <Show
        when={canQuitService()}
        fallback={
          <span class="set-row__desc" style={{ 'max-width': '220px' }}>
            Quit it from the tray, or run office-daemon ctl shutdown.
          </span>
        }
      >
        <Button size="sm" variant="danger-ghost" disabled={!live()} onClick={() => setConfirm(true)}>
          Quit service
        </Button>
      </Show>
      <Show when={confirm()}>
        <ConfirmDialog
          title="Quit the office service?"
          body="Every agent stops at its next step boundary and keeps its context. Nothing runs until you open the app again, which starts the service."
          confirmLabel="Quit service"
          busy={busy()}
          onConfirm={() => void quit()}
          onCancel={() => setConfirm(false)}
        />
      </Show>
    </Row>
  );
}
