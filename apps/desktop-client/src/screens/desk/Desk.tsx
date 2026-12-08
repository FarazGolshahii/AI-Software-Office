// Your desk (Kickoff artboard, plan P2.6): every project on the left, the brief for a new or
// draft project in the middle, and who will work on it with what happens next on the right.
// "Save draft" creates or updates the draft; "Start project" starts it and opens the floor.

import { useNavigate } from '@solidjs/router';
import { createMemo, createSignal, For, Match, onMount, Show, Switch } from 'solid-js';
import { Initial } from '../../components/product/Agent';
import { hashHref, ROUTES, useOverlays } from '../../components/shell/nav';
import { WaitForOffice } from '../../components/shell/Wait';
import { Button, IconButton, LinkButton } from '../../components/ui/Button';
import { Notice } from '../../components/ui/Feedback';
import { Field, MoneyInput, parseMoney, Select, TextArea, TextInput } from '../../components/ui/Field';
import { Checkbox, Switch as Toggle } from '../../components/ui/Selection';
import { Icon } from '../../design/Icon';
import { listJoin, modelLabel } from '../../lib/format';
import { canPickPaths, pickFiles, pickFolder } from '../../lib/native';
import type { GateSettings, Project, ProjectSummary, WorkspaceCheck } from '../../protocol';
import { useSettings, useTemplates } from '../../stores/catalog';
import { followProject, office, query, request, switchToProject } from '../../stores/office';
import { agentsInOrder, isScrumMaster } from '../../stores/selectors';
import { toast, toastError } from '../../stores/ui';
import { askState, loadSetup, presetSeats, presetWithoutScrumMaster, saveSetup, shortRoleKey, slugOf, teamSeats, workspaceChecks, type CheckLine, type Seat } from '../onboarding/setup';
import {
  askNote,
  briefError,
  briefHint,
  CAP_PRESETS,
  capError,
  capText,
  castOf,
  dailyError,
  DEFAULT_GATES,
  defaultDaily,
  fileName,
  GATE_KEYS,
  gateText,
  isReferenceFile,
  nameError,
  planSteps,
  projectGlyph,
  projectSub,
  projectTarget,
  REFERENCE_EXTENSIONS,
  sortProjects,
  warnLine,
  type ProjectGlyph,
} from './model';
import './desk.css';

export default function Desk() {
  return (
    <WaitForOffice>
      <DeskPage />
    </WaitForOffice>
  );
}

/** Resolves once this window follows `id` (the daemon answers a follow with a snapshot). */
function whenProject(id: string, ms = 8000): Promise<boolean> {
  return new Promise((resolve) => {
    if (office.project?.id === id) return resolve(true);
    const started = Date.now();
    const timer = setInterval(() => {
      if (office.project?.id === id) {
        clearInterval(timer);
        resolve(true);
      } else if (Date.now() - started > ms) {
        clearInterval(timer);
        resolve(false);
      }
    }, 40);
  });
}

function DeskPage() {
  const o = useOverlays();
  const draft = () => (o.params.new ? null : office.project?.status === 'DRAFT' ? office.project : null);
  const formKey = () => draft()?.id ?? 'new';
  return (
    <div class="desk">
      <ProjectsNav current={draft()?.id ?? null} isNew={!draft()} />
      <Show when={formKey()} keyed>
        {(key) => <KickoffForm draft={key === 'new' ? null : draft()} />}
      </Show>
    </div>
  );
}

// ---- Projects ----------------------------------------------------------------------------------

function ProjectsNav(props: { current: string | null; isNew: boolean }) {
  const navigate = useNavigate();
  const list = createMemo(() => sortProjects(office.projects));
  const [opening, setOpening] = createSignal<string | null>(null);

  async function open(p: ProjectSummary, e: MouseEvent) {
    const target = projectTarget(p);
    if (!target || e.ctrlKey || e.metaKey || e.shiftKey) return;
    e.preventDefault();
    if (opening()) return;
    setOpening(p.id);
    try {
      if (p.id !== office.project?.id) {
        await switchToProject(p.id);
        await whenProject(p.id);
      }
      navigate(target);
    } catch (err) {
      toastError(err, `Could not open ${p.name}`);
    } finally {
      setOpening(null);
    }
  }

  return (
    <nav class="desk-projects" aria-labelledby="desk-projects-h">
      <h2 id="desk-projects-h" class="desk-overline desk-projects__h">
        Projects
      </h2>
      <a class="desk-project" href={hashHref(ROUTES.desk, { new: '1' })} aria-current={props.isNew ? 'page' : undefined}>
        <ProjectGlyphView kind="new" />
        <span class="desk-project__text">
          <span class="desk-project__name">New project</span>
          <span class="desk-project__sub">{props.isNew ? 'Draft' : 'Start from a new brief'}</span>
        </span>
      </a>
      <For each={list()}>
        {(p) => (
          <Show
            when={projectTarget(p)}
            fallback={
              <div class="desk-project desk-project--archived">
                <ProjectGlyphView kind="archived" />
                <span class="desk-project__text">
                  <span class="desk-project__name">{p.name}</span>
                  <span class="desk-project__sub">{projectSub(p)}</span>
                </span>
              </div>
            }
          >
            {(target) => (
              <a
                class="desk-project"
                href={hashHref(target())}
                aria-current={p.id === props.current ? 'page' : undefined}
                aria-busy={opening() === p.id ? 'true' : undefined}
                onClick={(e) => void open(p, e)}
              >
                <ProjectGlyphView kind={projectGlyph(p.status)} />
                <span class="desk-project__text">
                  <span class="desk-project__name">{p.name}</span>
                  <span class="desk-project__sub">{projectSub(p)}</span>
                </span>
              </a>
            )}
          </Show>
        )}
      </For>
    </nav>
  );
}

function ProjectGlyphView(props: { kind: ProjectGlyph }) {
  return (
    <span class="desk-project__glyph" data-kind={props.kind} aria-hidden="true">
      <Switch>
        <Match when={props.kind === 'new'}>
          <svg width="16" height="16" viewBox="0 0 24 24">
            <path d="M12 5v14M5 12h14" />
          </svg>
        </Match>
        <Match when={props.kind === 'building'}>
          <svg width="16" height="16" viewBox="0 0 12 12">
            <circle cx="6" cy="6" r="6" />
            <path d="M3.4 6h.01M6 6h.01M8.6 6h.01" />
          </svg>
        </Match>
        <Match when={props.kind === 'paused'}>
          <Icon name="pause" size={16} />
        </Match>
        <Match when={props.kind === 'delivered'}>
          <svg width="16" height="16" viewBox="0 0 16 16">
            <path d="M3.5 8.4 6.4 11.2 12.5 5" />
          </svg>
        </Match>
        <Match when={props.kind === 'archived'}>
          <svg width="16" height="16" viewBox="0 0 24 24">
            <path d="M4 5h16v4H4zM5.5 9v10h13V9M10 13h4" />
          </svg>
        </Match>
      </Switch>
    </span>
  );
}

// ---- The brief ---------------------------------------------------------------------------------

interface Attachment {
  name: string;
  /** Desktop app: the daemon copies the file at start. */
  path: string | null;
  /** Dev browser: the text, added to the library after start. */
  text: string | null;
}

const MAX_REFERENCE_BYTES = 2_000_000;

function KickoffForm(props: { draft: Project | null }) {
  const o = useOverlays();
  const navigate = useNavigate();
  const templates = useTemplates();
  const settings = useSettings();
  const setup = loadSetup();
  // Initial values: the draft as saved, or what onboarding chose.
  const d = props.draft;
  const saved = d ? office.settings : null;
  const startCap = d?.budget_limit_usd ?? setup.budget;
  const savedDaily = saved?.budget_daily_usd ?? null;

  const [name, setName] = createSignal(d?.name ?? '');
  const [brief, setBrief] = createSignal(d?.brief ?? '');
  const [cap, setCap] = createSignal(capText(startCap));
  const [dailyOn, setDailyOn] = createSignal(savedDaily !== null);
  const [daily, setDaily] = createSignal(capText(savedDaily ?? defaultDaily(startCap)));
  const [gates, setGates] = createSignal<GateSettings>({ ...(saved?.gates ?? DEFAULT_GATES) });
  const [workspace, setWorkspace] = createSignal<string | null>(d ? d.workspace_path : setup.workspace);
  const [check, setCheck] = createSignal<WorkspaceCheck | null>(null);
  const [checking, setChecking] = createSignal(false);
  const [checkErr, setCheckErr] = createSignal<string | null>(null);
  const [typing, setTyping] = createSignal(!d && !canPickPaths() && !setup.workspace);
  const [typed, setTyped] = createSignal(setup.workspace ?? '');
  const [team, setTeam] = createSignal(setup.team === 'import' && !setup.preset?.json ? 'full-stack' : setup.team);
  const preset = setup.preset;
  const [attachments, setAttachments] = createSignal<Attachment[]>([]);
  const [tried, setTried] = createSignal<'save' | 'start' | null>(null);
  const [busy, setBusy] = createSignal<'save' | 'start' | 'hire' | null>(null);
  let fileInput: HTMLInputElement | undefined;
  let nameEl: HTMLInputElement | undefined;
  let briefEl: HTMLTextAreaElement | undefined;
  let capEl: HTMLInputElement | undefined;

  // ---- The crew and the plan

  const crew = createMemo<Seat[]>(() => {
    if (props.draft) {
      return agentsInOrder(office).map((a) => ({ role: a.role, name: a.name, title: a.title, short: shortRoleKey(a.role, a.title), tint: a.avatar_tint, model: a.primary_model }));
    }
    const t = templates();
    if (team() === 'import' && preset?.json) {
      const own = (presetSeats(preset.json)?.seats ?? []).filter((s) => s.role !== 'SCRUM_MASTER');
      const sm = t ? teamSeats(t.teams.find((x) => x.key === 'scrum-only') ?? null, t.roles) : [];
      return [...own, ...sm];
    }
    if (!t) return [];
    const seats = teamSeats(t.teams.find((x) => x.key === team()) ?? null, t.roles);
    return [...seats.filter((s) => s.role !== 'SCRUM_MASTER'), ...seats.filter((s) => s.role === 'SCRUM_MASTER')];
  });
  const cast = createMemo(() => castOf(crew()));
  const plan = createMemo(() => planSteps(cast(), gates()));
  const teamOptions = createMemo(() => {
    const t = templates()?.teams ?? [];
    const opts = t.map((x) => ({ value: x.key, label: x.name }));
    if (preset?.json) opts.push({ value: 'import', label: preset.name });
    if (!opts.some((x) => x.value === team())) opts.unshift({ value: team(), label: team() });
    return opts;
  });
  const warnFraction = () => (props.draft ? (office.settings?.warn_fraction ?? 0.8) : 0.8);
  const ask = () => {
    const policy = settings.data()?.policy;
    return policy ? askState(policy) : null;
  };

  // ---- The workspace

  async function runCheck(path: string) {
    setWorkspace(path);
    setChecking(true);
    setCheckErr(null);
    try {
      const r = await query({ type: 'CheckWorkspace', path }, 'Workspace');
      setCheck(r.check);
      setTyping(false);
    } catch (e) {
      setCheck(null);
      setCheckErr(e instanceof Error ? e.message : String(e));
    } finally {
      setChecking(false);
    }
  }
  onMount(() => {
    const w = workspace();
    if (w) void runCheck(w);
  });

  async function chooseFolder() {
    if (!canPickPaths()) {
      setTyped(workspace() ?? '');
      setTyping(true);
      return;
    }
    const picked = await pickFolder('Choose the project folder', workspace() ?? undefined);
    if (picked) void runCheck(picked);
  }

  /**
   * Problems with the folder. A draft's own name in `used_by` is not one, and neither is a
   * missing folder for a new project: CreateProject creates it.
   */
  const folderLines = createMemo<CheckLine[]>(() => {
    const c = check();
    if (!c) return [];
    return workspaceChecks(c, slug()).filter((l) => l.tone !== 'ok' && !(props.draft && l.id === 'used') && !(!props.draft && l.id === 'exists'));
  });
  const slug = () => props.draft?.slug ?? slugOf(name());
  const folderSub = () => {
    if (checking()) return 'Checking the folder…';
    if (checkErr()) return 'This folder could not be checked.';
    const c = check();
    if (!workspace()) return 'Choose the folder the agents may work in.';
    if (!c) return `Agents work on ai-office/${slug()}.`;
    if (!c.exists) return 'Not found. The office creates it when you save.';
    if (!c.is_repo) return `Not a Git repository yet; the office initializes it when the project starts.`;
    return `Agents work on ai-office/${slug()}; ${c.branch ?? 'your branches'} stays yours.`;
  };

  // ---- Checks

  const capValue = () => parseMoney(cap());
  const dailyValue = () => (dailyOn() ? parseMoney(daily()) : null);
  const nameErr = () => nameError(name());
  const briefErr = () => (tried() === 'start' ? briefError(brief()) : null);
  const capErr = () => capError(cap());
  const dailyErr = () => (dailyOn() ? dailyError(daily()) : null);
  const dailyHint = () => {
    const v = dailyValue();
    return v !== null && v > capValue() ? 'This is above the project cap, so the project cap stops spending first.' : 'Agents pause for the rest of the day when they reach it.';
  };
  /** A folder problem that blocks saving (anything but the repository having no commits). */
  const folderErr = (forStart: boolean) => {
    if (props.draft && !forStart) return null;
    if (!workspace()) return 'Choose a folder for the project.';
    if (checkErr()) return `That folder could not be checked: ${checkErr()}`;
    const bad = folderLines().find((l) => l.tone === 'error' && (forStart || l.id !== 'git'));
    return bad ? `${bad.title}.` : null;
  };
  const errors = (forStart: boolean) =>
    [nameErr(), forStart ? briefError(brief()) : null, capErr(), dailyErr(), folderErr(forStart)].filter((x): x is string => !!x);
  const shownName = () => (tried() ? nameErr() : null);
  const shownCap = () => (tried() ? capErr() : null);
  const shownDaily = () => (tried() ? dailyErr() : null);
  const shownFolder = () => (tried() ? folderErr(tried() === 'start') : null);

  function focusFirstError(forStart: boolean) {
    if (nameErr()) return nameEl?.focus();
    if (forStart && briefError(brief())) return briefEl?.focus();
    if (capErr()) return capEl?.focus();
    if (dailyErr()) return document.getElementById('desk-daily')?.focus();
    document.getElementById('desk-folder')?.scrollIntoView({ block: 'center', behavior: 'smooth' });
  }

  // ---- Saving and starting

  async function createDraft(): Promise<string> {
    const importJson = team() === 'import' ? (preset?.json ?? null) : null;
    const teamKey = importJson ? 'scrum-only' : team() === 'import' ? (preset?.path ?? 'full-stack') : team();
    const r = await request({
      type: 'CreateProject',
      name: name().trim(),
      workspace_path: workspace()!,
      brief: brief(),
      budget_limit_usd: capValue(),
      budget_daily_usd: dailyValue(),
      gates: gates(),
      team_preset: teamKey,
    });
    if (!r || r.kind !== 'Created') throw new Error('The office did not create the project.');
    if (importJson) {
      try {
        await request({ type: 'ImportTeamPreset', project_id: r.id, preset_json: presetWithoutScrumMaster(importJson) });
      } catch (e) {
        toastError(e, `The draft is saved, but ${preset?.name ?? 'the team preset'} could not be hired`);
      }
    }
    saveSetup({ ...loadSetup(), workspace: workspace(), team: team(), budget: capValue() });
    followProject(r.id);
    return r.id;
  }

  /** Brings a draft up to the form (StartProject does not take a name or clear the daily cap). */
  async function syncDraft(p: Project) {
    await request({
      type: 'SaveDraft',
      project_id: p.id,
      name: name().trim(),
      brief: brief(),
      budget_limit_usd: capValue(),
      budget_daily_usd: dailyValue(),
      gates: gates(),
    });
    if (!dailyOn() && office.settings?.budget_daily_usd != null) {
      await request({ type: 'SetDailyCap', project_id: p.id, daily_cap_usd: null });
    }
  }

  async function save() {
    setTried('save');
    if (errors(false).length) return focusFirstError(false);
    setBusy('save');
    try {
      if (props.draft) {
        await syncDraft(props.draft);
        toast({ text: 'Saved the draft.', tone: 'success' });
      } else {
        const id = await createDraft();
        await whenProject(id);
        navigate(ROUTES.desk, { replace: true });
        toast({ text: `Saved ${name().trim()} as a draft.`, tone: 'success' });
      }
    } catch (e) {
      toastError(e, 'Could not save the draft');
    } finally {
      setBusy(null);
    }
  }

  async function start() {
    setTried('start');
    if (errors(true).length) return focusFirstError(true);
    setBusy('start');
    let id = props.draft?.id ?? null;
    try {
      if (props.draft) await syncDraft(props.draft);
      else id = await createDraft();
      const files = attachments();
      await request({
        type: 'StartProject',
        project_id: id!,
        brief: brief(),
        budget_limit_usd: capValue(),
        budget_daily_usd: dailyValue(),
        gates: gates(),
        attachments: files.filter((a) => a.path).map((a) => a.path!),
      });
      for (const a of files.filter((f) => !f.path && f.text !== null)) {
        try {
          await request({ type: 'AddDoc', project_id: id!, path: `docs/references/${a.name}`, title: a.name, group: 'OTHER', content: a.text });
        } catch (e) {
          toastError(e, `Could not attach ${a.name}`);
        }
      }
      await whenProject(id!);
      navigate(ROUTES.office);
      toast({ text: `${name().trim()} has started. ${cast().pm ?? 'The analyst'} is reading the brief.`, tone: 'success' });
    } catch (e) {
      toastError(e, 'Could not start the project');
      // A new project may exist as a draft now: show it, with the form as typed.
      if (!props.draft && id) {
        await whenProject(id);
        navigate(ROUTES.desk, { replace: true });
      }
    } finally {
      setBusy(null);
    }
  }

  async function hire() {
    if (props.draft) return o.openDialog('hire', { step: '1' });
    setTried('save');
    if (errors(false).length) {
      toast({ text: 'Name the project and choose its folder first. It is saved as a draft so you can hire for it.' });
      return focusFirstError(false);
    }
    setBusy('hire');
    try {
      const id = await createDraft();
      await whenProject(id);
      o.go(ROUTES.desk, { dialog: 'hire', step: '1' });
    } catch (e) {
      toastError(e, 'Could not save the draft');
    } finally {
      setBusy(null);
    }
  }

  // ---- References

  function addFiles(items: Attachment[]) {
    setAttachments((prev) => {
      const seen = new Set(prev.map((a) => a.name.toLowerCase()));
      return [...prev, ...items.filter((a) => !seen.has(a.name.toLowerCase()))];
    });
  }

  async function attach() {
    if (canPickPaths()) {
      const paths = await pickFiles('Attach references', [...REFERENCE_EXTENSIONS]);
      addFiles(paths.map((p) => ({ name: fileName(p), path: p, text: null })));
    } else {
      fileInput?.click();
    }
  }

  async function onFiles(list: FileList | null) {
    const files = [...(list ?? [])];
    const skipped = files.filter((f) => !isReferenceFile(f.name) || f.size > MAX_REFERENCE_BYTES);
    const read = await Promise.all(
      files.filter((f) => !skipped.includes(f)).map(async (f) => ({ name: f.name, path: null, text: await f.text() }) satisfies Attachment),
    );
    addFiles(read);
    if (skipped.length) {
      toast({ text: `${listJoin(skipped.map((f) => f.name))} ${skipped.length === 1 ? 'was' : 'were'} skipped: attach text files under 2 MB, like Markdown, plain text, JSON or code.` });
    }
    if (fileInput) fileInput.value = '';
  }

  return (
    <>
      <section class="desk-brief" aria-labelledby="desk-brief-h" aria-busy={busy() ? 'true' : undefined}>
        <div class="desk-brief__body">
          <div>
            <span class="desk-overline">Your desk</span>
            <h1 id="desk-brief-h" class="desk-title">
              What should the office build?
            </h1>
          </div>

          <Field label="Project name" id="desk-name" error={shownName()}>
            {(f) => (
              <TextInput
                ref={nameEl}
                id={f.id}
                class="desk-input"
                value={name()}
                placeholder="Task Management SaaS MVP"
                invalid={f.invalid}
                aria-describedby={f.describedBy}
                onInput={(e) => setName(e.currentTarget.value)}
              />
            )}
          </Field>

          <div class="field" id="desk-folder" role="group" aria-labelledby="desk-folder-l">
            <span id="desk-folder-l" class="field__label">
              Workspace
            </span>
            <div class="desk-folder">
              <span class="desk-folder__icon" aria-hidden="true">
                <Icon name="folder" size={20} />
              </span>
              <span class="desk-folder__text">
                <span class="desk-folder__path">{workspace() ?? 'No folder chosen'}</span>
                <span class="desk-folder__sub" aria-live="polite">
                  {folderSub()}
                </span>
              </span>
              <Show when={!props.draft && !typing()}>
                <Button size="sm" busy={checking()} onClick={() => void chooseFolder()}>
                  {workspace() ? 'Change…' : 'Choose folder…'}
                </Button>
              </Show>
            </div>
            <Show when={!props.draft && typing()}>
              <form
                class="desk-typed"
                onSubmit={(e) => {
                  e.preventDefault();
                  if (typed().trim()) void runCheck(typed().trim());
                }}
              >
                <TextInput
                  mono
                  value={typed()}
                  placeholder={'C:\\Projects\\task-saas'}
                  aria-label="Folder path"
                  onInput={(e) => setTyped(e.currentTarget.value)}
                />
                <Button type="submit" size="sm" busy={checking()}>
                  Check folder
                </Button>
                <Show when={workspace()}>
                  <Button size="sm" variant="ghost" onClick={() => setTyping(false)}>
                    Cancel
                  </Button>
                </Show>
              </form>
            </Show>
            <Show when={folderLines().length}>
              <ul class="desk-checks">
                <For each={folderLines()}>
                  {(l) => (
                    <li data-tone={l.tone}>
                      <Icon name={l.tone === 'error' ? 'warning' : 'info'} size={16} />
                      <span>
                        <strong>{l.title}.</strong> {l.desc}
                      </span>
                      <Show when={l.id === 'git' && check()?.is_repo && !check()?.has_commits}>
                        <Button size="xs" busy={checking()} onClick={() => workspace() && void runCheck(workspace()!)}>
                          Check again
                        </Button>
                      </Show>
                    </li>
                  )}
                </For>
              </ul>
            </Show>
            <Show when={shownFolder()}>
              <span class="field__error" role="alert">
                <Icon name="info" size={16} />
                {shownFolder()}
              </span>
            </Show>
          </div>

          <Field label="Brief" id="desk-brief" error={briefErr()}>
            {(f) => (
              <>
                <TextArea
                  ref={briefEl}
                  id={f.id}
                  class="desk-textarea"
                  rows={6}
                  value={brief()}
                  placeholder="A task and time tracker for small teams. Members create tasks, drag them across a board and time each one. React and TypeScript on the front end; Node.js and SQLite on the back end."
                  invalid={f.invalid}
                  aria-describedby={f.describedBy ? `${f.describedBy} desk-brief-hint` : 'desk-brief-hint'}
                  onInput={(e) => setBrief(e.currentTarget.value)}
                />
                <div class="desk-brief__row">
                  <span id="desk-brief-hint" class="desk-muted">
                    {briefHint(cast())}
                  </span>
                  <Button size="sm" icon="attach" onClick={() => void attach()}>
                    Attach references
                  </Button>
                  <input
                    ref={fileInput}
                    type="file"
                    multiple
                    hidden
                    accept={REFERENCE_EXTENSIONS.map((x) => `.${x}`).join(',')}
                    onChange={(e) => void onFiles(e.currentTarget.files)}
                  />
                </div>
                <Show when={attachments().length}>
                  <ul class="desk-files" aria-label="Attached references">
                    <For each={attachments()}>
                      {(a) => (
                        <li class="desk-file">
                          <Icon name="document" size={16} />
                          <span class="desk-file__name" title={a.path ?? a.name}>
                            {a.name}
                          </span>
                          <IconButton icon="close" label={`Remove ${a.name}`} onClick={() => setAttachments((l) => l.filter((x) => x !== a))} />
                        </li>
                      )}
                    </For>
                    <li class="desk-files__note">Copied to docs/references when the project starts.</li>
                  </ul>
                </Show>
              </>
            )}
          </Field>

          <fieldset class="desk-fieldset">
            <legend>Budget cap</legend>
            <div class="desk-caps">
              <For each={CAP_PRESETS}>
                {(v) => (
                  <button type="button" class="desk-cap" aria-pressed={capValue() === v ? 'true' : 'false'} onClick={() => setCap(capText(v))}>
                    ${v}
                  </button>
                )}
              </For>
              <span class="desk-custom" data-invalid={shownCap() ? 'true' : 'false'}>
                <label for="desk-cap">Custom $</label>
                <input
                  ref={capEl}
                  id="desk-cap"
                  type="text"
                  inputmode="decimal"
                  value={cap()}
                  aria-invalid={shownCap() ? 'true' : undefined}
                  aria-describedby={shownCap() ? 'desk-cap-err' : undefined}
                  onInput={(e) => setCap(e.currentTarget.value)}
                  onBlur={() => {
                    const v = capValue();
                    if (Number.isFinite(v) && v > 0) setCap(capText(v));
                  }}
                />
              </span>
            </div>
            <Show when={shownCap()}>
              <span id="desk-cap-err" class="field__error" role="alert">
                <Icon name="info" size={16} />
                {shownCap()}
              </span>
            </Show>
            <Checkbox
              checked={dailyOn()}
              onChange={(on) => {
                setDailyOn(on);
                if (on && !daily().trim()) setDaily(capText(defaultDaily(capValue())));
              }}
              label="Also cap spending per day"
            />
            <Show when={dailyOn()}>
              <div class="desk-daily">
                <MoneyInput
                  id="desk-daily"
                  value={daily()}
                  onInput={setDaily}
                  suffix="a day"
                  label="Daily cap"
                  invalid={!!shownDaily()}
                  describedBy="desk-daily-note"
                />
                <span id="desk-daily-note" class={shownDaily() ? 'field__error' : 'desk-muted'} role={shownDaily() ? 'alert' : undefined}>
                  {shownDaily() ?? dailyHint()}
                </span>
              </div>
            </Show>
            <span class="desk-info">
              <Icon name="info" size={16} />
              {warnLine(cast(), warnFraction())}
            </span>
          </fieldset>

          <fieldset class="desk-fieldset">
            <legend>Approval gates</legend>
            <div class="desk-gates">
              <For each={GATE_KEYS}>
                {(k) => (
                  <div class="desk-gate" data-on={gates()[k] ? 'true' : 'false'}>
                    <svg class="desk-gate__gem" width="16" height="16" viewBox="0 0 12 12" aria-hidden="true">
                      <path d="M6 0.8 11.2 6 6 11.2 0.8 6z" />
                    </svg>
                    <span class="desk-gate__text">
                      <span id={`desk-gate-${k}`} class="desk-gate__title">
                        {gateText(k, cast()).title}
                      </span>
                      <span id={`desk-gate-${k}-d`} class="desk-gate__desc">
                        {gateText(k, cast()).desc}
                      </span>
                    </span>
                    <Toggle
                      decision
                      checked={gates()[k]}
                      labelledBy={`desk-gate-${k}`}
                      describedBy={`desk-gate-${k}-d`}
                      onChange={(on) => setGates({ ...gates(), [k]: on })}
                    />
                  </div>
                )}
              </For>
            </div>
            <span class="desk-muted">
              {askNote(ask())} <a href={`${hashHref(ROUTES.settings)}#policy`}>Change that in Settings.</a>
            </span>
          </fieldset>
        </div>
        <footer class="desk-brief__foot">
          <Show when={tried() && errors(tried() === 'start').length}>
            <span class="desk-brief__problem" role="status">
              {errors(tried() === 'start').length === 1 ? 'One thing to fix above.' : `${errors(tried() === 'start').length} things to fix above.`}
            </span>
          </Show>
          <Button size="lg" busy={busy() === 'save'} disabled={!!busy() && busy() !== 'save'} onClick={() => void save()}>
            Save draft
          </Button>
          <Button variant="primary" size="lg" trailingIcon="next" busy={busy() === 'start'} disabled={!!busy() && busy() !== 'start'} onClick={() => void start()}>
            Start project
          </Button>
        </footer>
      </section>

      <aside class="desk-aside" aria-label="Team and plan">
        <section class="desk-card" aria-labelledby="desk-crew-h">
          <div class="desk-card__head">
            <h2 id="desk-crew-h" class="desk-card__title">
              Who works on it
            </h2>
            <LinkButton disabled={!!busy()} onClick={() => void hire()}>
              {busy() === 'hire' ? 'Saving…' : 'Hire'}
            </LinkButton>
          </div>
          <Show when={!props.draft}>
            <Select class="desk-team" aria-label="Starter team" options={teamOptions()} value={team()} onChange={setTeam} />
          </Show>
          <Show when={crew().length} fallback={<p class="desk-muted">{templates() || props.draft ? 'Nobody is seated yet. Hire someone to read the brief.' : 'Loading the team…'}</p>}>
            <ul class="desk-crew">
              <For each={crew()}>
                {(m) => (
                  <li>
                    <Initial name={m.name} tint={m.tint} size={28} />
                    <span class="desk-crew__who">
                      <strong>{m.name}</strong> <span>{m.short}</span>
                    </span>
                    <span class="desk-crew__model">{m.model ? modelLabel(m.model) : ''}</span>
                  </li>
                )}
              </For>
            </ul>
          </Show>
          <Show when={crew().length && !cast().pm && !crew().every((m) => isScrumMaster({ role: m.role, is_fixed: false }))}>
            <Notice tone="warning">Nobody is hired as the analyst. The office starts by handing the brief to whoever receives it from you.</Notice>
          </Show>
        </section>

        <section class="desk-card" aria-labelledby="desk-next-h">
          <h2 id="desk-next-h" class="desk-card__title">
            What happens next
          </h2>
          <ol class="desk-plan">
            <For each={plan()}>
              {(s) => (
                <li data-gate={s.gate ? 'true' : 'false'}>
                  <span class="desk-plan__n" aria-hidden="true">
                    {s.n}
                  </span>
                  <span>{s.text}</span>
                </li>
              )}
            </For>
          </ol>
        </section>
      </aside>
    </>
  );
}
