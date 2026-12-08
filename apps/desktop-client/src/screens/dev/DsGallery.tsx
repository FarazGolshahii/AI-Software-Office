// Dev-only component gallery (plan P2.4, route `/__ds`): every core and product component as the
// app renders it, in both themes, laid out like the DS-Components, DS-Product and DS-States
// artboards. Product components run on a sample office (gallery-data.ts) through the real
// selectors, so a change to a selector or a component shows up here. Tokens, type and icons live
// on the foundations page (`/__ds/foundations`).

import { createSignal, For, onCleanup, onMount, Show, type JSX } from 'solid-js';
import { AgentAvatar, AgentRow, Initial, StatusDotPill, StatusPill } from '../../components/product/Agent';
import { AlertCard, SeverityTag, type AlertActionRequest } from '../../components/product/AlertCard';
import { lineKind } from '../../components/product/LiveStream';
import { BudgetGauge, StatTile } from '../../components/product/Money';
import { DefectReportView, HandoffPacketView } from '../../components/product/Packets';
import { PipelineStrip } from '../../components/product/Pipeline';
import { TaskCard, taskCardModel } from '../../components/product/Task';
import { LogoMark } from '../../components/shell/LogoMark';
import { hashHref } from '../../components/shell/nav';
import { Button, IconButton, LinkButton, type ButtonVariant } from '../../components/ui/Button';
import { Dot, EmptyState, Meter, Notice, Skeleton, Tag, type MeterTone, type NoticeTone, type TagTone } from '../../components/ui/Feedback';
import { Field, MoneyInput, parseMoney, SearchInput, Select, TextArea, TextInput } from '../../components/ui/Field';
import { StepTabs, tabPanelProps, UnderlineTabs } from '../../components/ui/Nav';
import { ConfirmDialog, Dialog, Drawer, Popover } from '../../components/ui/Overlay';
import { Checkbox, ChoiceCard, FilterChips, Radio, Segmented, Slider, Stepper, Switch, SwitchRow } from '../../components/ui/Selection';
import { AGENT_STATE_TO_VISIBLE, BOARD_COLUMNS, TASK_STATUS_TO_COLUMN, VISIBLE_STATES, type BoardColumn, type VisibleState } from '../../design/status';
import { money } from '../../lib/format';
import type { AlertSeverity, BudgetState } from '../../protocol';
import { now } from '../../stores/office';
import { agentActivity, agentSpend, budgetGauge, pipeline, shortRole } from '../../stores/selectors';
import { applyTheme, theme as appTheme, toast, type Theme } from '../../stores/ui';
import { AGENTS, ALERTS, DEFECT, HANDOFF, STREAM_SAMPLE, TASKS, budget, officeAtGate, sampleOffice } from './gallery-data';
import './DsGallery.css';

// ---- Copy from the artboards -------------------------------------------------------------------

const TOC: readonly { group: string; items: readonly (readonly [string, string])[] }[] = [
  {
    group: 'Core components',
    items: [
      ['buttons', 'Buttons'],
      ['fields', 'Text fields'],
      ['selection', 'Selection'],
      ['navigation', 'Navigation'],
      ['feedback', 'Feedback'],
      ['overlays', 'Dialogs and overlays'],
      ['table', 'Table and empty state'],
    ],
  },
  {
    group: 'Product components',
    items: [
      ['agent-row', 'AgentRow'],
      ['task-card', 'TaskCard'],
      ['money', 'BudgetGauge · Pipeline'],
      ['alert', 'ScrumAlert'],
      ['handoff', 'HandoffPacket · DefectReport'],
      ['stream', 'LiveStream'],
      ['tap', 'ShoulderTap · Consult'],
      ['stat', 'StatTile'],
    ],
  },
  {
    group: 'Status system',
    items: [
      ['agent-states', 'Agent states'],
      ['lifecycle', 'Task lifecycle'],
      ['severity', 'Alert severity'],
      ['budget-states', 'Budget states'],
    ],
  },
];

const BUTTONS: readonly { variant: ButtonVariant; name: string; label: string; use: string }[] = [
  { variant: 'primary', name: 'Primary', label: 'Assign', use: 'The one main action of a view: Hire, Start, Assign.' },
  { variant: 'strong', name: 'Strong', label: 'Review defect', use: 'Main action inside an alert or a card on color.' },
  { variant: 'secondary', name: 'Secondary', label: 'Inspect', use: 'Everything else that sits next to a primary.' },
  { variant: 'ghost', name: 'Ghost', label: 'Save as template', use: 'Low-emphasis actions and inline links.' },
  { variant: 'decision', name: 'Decision', label: 'Approve', use: 'Your decisions only: approve a gate, raise a cap, allow an install.' },
  { variant: 'decision-outline', name: 'Decision outline', label: 'Send back', use: 'The other answer next to a decision.' },
  { variant: 'danger', name: 'Danger', label: 'Dismiss', use: 'Removing an employee or discarding work, after a confirm.' },
  { variant: 'danger-ghost', name: 'Danger ghost', label: 'Discard turn', use: 'A destructive action that is not the main one.' },
  { variant: 'plain', name: 'Plain', label: 'Cancel', use: 'Quiet actions in toolbars and dialog footers.' },
];

const TAGS: readonly (readonly [TagTone, string])[] = [
  ['neutral', 'Neutral'],
  ['info', 'In QA'],
  ['done', 'Done'],
  ['working', 'Streaming'],
  ['waiting', 'Waiting on 108'],
  ['error', 'Rework 3/3'],
  ['decision', 'Needs you'],
  ['paused', 'Benched'],
  ['strong', 'Security'],
  ['outline', 'Draft'],
];

const NOTICES: readonly { tone: NoticeTone; title?: string; text: string }[] = [
  { tone: 'neutral', text: 'No unguarded loops. Rework stops after 3 rounds.' },
  { tone: 'info', text: 'Keys live in your system keychain, never in project files.' },
  { tone: 'success', title: 'All checks passed', text: 'Mia ran 14 tests on the integration branch.' },
  { tone: 'warning', title: '80% of the budget is spent', text: 'Sam posted a warning; work continues.' },
  { tone: 'error', title: 'The office service stopped', text: 'Agents stay paused until it is back.' },
  { tone: 'decision', title: 'This gate waits for you', text: 'Nothing is spent while it waits.' },
];

const METERS: readonly { tone: MeterTone; value: number; label: string }[] = [
  { tone: 'running', value: 0.28, label: 'Running · 28%' },
  { tone: 'soft_cap', value: 0.82, label: 'Soft cap · 82%' },
  { tone: 'frozen', value: 1, label: 'Capped · 100%' },
  { tone: 'done', value: 0.57, label: 'Done · 57%' },
  { tone: 'neutral', value: 0.4, label: 'Neutral · 40%' },
];

const AGENT_STATES: Readonly<Record<VisibleState, { meaning: string; floor: string; actions: string }>> = {
  idle: {
    meaning: 'Nothing in the queue. Ready for a task.',
    floor: 'Relaxed at the desk, green screen, no papers.',
    actions: 'Assign a task, bench, dismiss.',
  },
  working: {
    meaning: 'Thinking, coding, testing or walking a handoff.',
    floor: 'Amber pulse, glowing screen, papers stack up when work queues.',
    actions: 'Inspect live work, tap on the shoulder.',
  },
  waiting: {
    meaning: 'On a colleague, a free slot or your approval.',
    floor: 'Orange ring; a dotted link shows who it waits on.',
    actions: 'Approve, answer, reassign.',
  },
  error: {
    meaning: 'Stuck after repeated failures. Needs you.',
    floor: 'Red beacon blinks three times, then a steady halo.',
    actions: 'Review the defect, tap in, hire help.',
  },
  paused: {
    meaning: 'Benched by you or stopped at the budget cap. Costs nothing.',
    floor: 'Dimmed desk, dark screen.',
    actions: 'Resume, or raise the cap.',
  },
};

const COLUMN_COPY: Readonly<Record<BoardColumn, { desc: string; tag?: readonly [TagTone, string] }>> = {
  backlog: { desc: 'Planned; dependencies not done yet.' },
  ready: { desc: 'Every dependency is done. Waiting for a free agent with the role.' },
  in_progress: { desc: 'Claimed by an agent and running, paused for you, or back for rework.', tag: ['decision', 'Needs you'] },
  in_review: { desc: 'Submitted to QA or a reviewer.' },
  blocked: { desc: 'Hit the rework limit. Routing stops until you step in.', tag: ['error', 'Rework 3/3'] },
  done: { desc: 'Verified, committed to its branch; downstream tasks unlock.' },
};

const SEVERITIES: readonly { severity: AlertSeverity; when: string; what: string }[] = [
  { severity: 'CRITICAL', when: 'Work has stopped.', what: 'Failure loops, budget cap, low disk. Pinned to the top until resolved.' },
  { severity: 'NEEDS_YOU', when: 'A decision is yours.', what: 'Gates, package installs, deletes. The task waits; nothing is spent.' },
  { severity: 'WARNING', when: 'Heading for trouble.', what: '80% of budget, a bottleneck, a long-idle agent with matching work.' },
  { severity: 'SECURITY', when: 'The sandbox said no.', what: 'Blocked commands and path escapes. Logged with the exact attempt.' },
  { severity: 'INFO', when: 'Good to know.', what: 'Model fallbacks, recoveries after a restart, finished phases.' },
];

const BUDGET_STATES: readonly { state: BudgetState; spent: number; name: string; desc: string }[] = [
  { state: 'DRAFT', spent: 0, name: 'Draft', desc: 'Nothing runs until you start the project.' },
  { state: 'LIVE', spent: 1.42, name: 'Running', desc: 'Blue fill on a blue track. The note shows the burn rate per hour.' },
  { state: 'GATE', spent: 0.62, name: 'On hold', desc: 'A gate waits for you. Nothing is spent while it waits.' },
  { state: 'WARNING', spent: 4.12, name: 'Soft cap', desc: 'Amber from 80%. Sam posts a warning; work continues.' },
  { state: 'FROZEN', spent: 5, name: 'Frozen', desc: 'Red at 100%. Every agent pauses at a step boundary until you raise the cap.' },
  { state: 'DONE', spent: 2.85, name: 'Complete', desc: 'The fill keeps its blue; the note turns green when the last card is done.' },
];

// ---- Layout helpers ----------------------------------------------------------------------------

function Group(props: { id: string; overline: string; title: string; lede: string; children: JSX.Element }) {
  return (
    <div class="dsg-group" role="group" aria-labelledby={`dsg-g-${props.id}`}>
      <div class="dsg-group__head">
        <span class="t-overline">{props.overline}</span>
        <h2 id={`dsg-g-${props.id}`} class="t-title-lg">
          {props.title}
        </h2>
        <p class="dsg-lede">{props.lede}</p>
      </div>
      {props.children}
    </div>
  );
}

function Section(props: { id: string; title: string; lede: string; children: JSX.Element }) {
  return (
    <section class="dsg-card" id={`dsg-sec-${props.id}`} aria-labelledby={`dsg-h-${props.id}`}>
      <div class="dsg-card__head">
        <h3 id={`dsg-h-${props.id}`} class="t-title-md" tabIndex={-1}>
          {props.title}
        </h3>
        <p class="dsg-lede">{props.lede}</p>
      </div>
      {props.children}
    </section>
  );
}

/** One specimen: a small label, the components, and an optional note under them. */
function Spec(props: { label: string; note?: string; wide?: boolean; column?: boolean; children: JSX.Element }) {
  return (
    <div class="dsg-spec" data-wide={props.wide ? 'true' : 'false'}>
      <span class="dsg-spec__label">{props.label}</span>
      <div class="dsg-spec__body" data-column={props.column ? 'true' : 'false'}>
        {props.children}
      </div>
      <Show when={props.note}>
        <span class="dsg-spec__note">{props.note}</span>
      </Show>
    </div>
  );
}

const sample = (what: string) => toast(`${what} · sample only`);

// ---- Page --------------------------------------------------------------------------------------

export default function DsGallery() {
  const [theme, setTheme] = createSignal<Theme>(appTheme());
  const pick = (next: Theme) => {
    setTheme(next);
    applyTheme(next);
  };
  // Leave the app in the theme the person chose.
  onCleanup(() => applyTheme());

  const jump = (id: string) => {
    const section = document.getElementById(`dsg-sec-${id}`);
    section?.scrollIntoView({ behavior: 'smooth', block: 'start' });
    document.getElementById(`dsg-h-${id}`)?.focus({ preventScroll: true });
  };

  return (
    <div class="dsg">
      <header class="dsg-head">
        <div class="dsg-brand">
          <LogoMark />
          <span class="t-overline">Office Core DS v1.0 · Components (dev)</span>
        </div>
        <h1 class="t-title-xl">Every component, as the app renders it</h1>
        <p class="t-body-lg dsg-lede">
          Core and product components on a sample office, wired through the same selectors as the screens. Compare with
          the DS-Components, DS-Product and DS-States artboards in <span class="mono">design/</span>. Tokens, type and
          icons are on the{' '}
          <a class="link" href={hashHref('/__ds/foundations')}>
            foundations page
          </a>
          .
        </p>
        <div class="dsg-theme" role="group" aria-label="Theme">
          <For each={['day', 'night'] as Theme[]}>
            {(t) => (
              <button type="button" aria-pressed={theme() === t} onClick={() => pick(t)}>
                {t === 'day' ? 'Day' : 'Night'}
              </button>
            )}
          </For>
        </div>
        <nav class="dsg-toc" aria-label="Gallery sections">
          <For each={TOC}>
            {(g) => (
              <div class="dsg-toc__group">
                <span class="dsg-toc__label">{g.group}</span>
                <span class="dsg-toc__items">
                  <For each={g.items}>
                    {([id, label]) => (
                      <button type="button" onClick={() => jump(id)}>
                        {label}
                      </button>
                    )}
                  </For>
                </span>
              </div>
            )}
          </For>
        </nav>
      </header>

      <Group
        id="core"
        overline="06 Components"
        title="Core components"
        lede="Real buttons, inputs and links, sized for a desktop pointer: 36 px controls by default, 32 px in dense rows, 40 px for the main action of a dialog. Every control shows the same focus ring."
      >
        <ButtonsSection />
        <FieldsSection />
        <SelectionSection />
        <NavigationSection />
        <FeedbackSection />
        <OverlaysSection />
        <TableSection />
      </Group>

      <Group
        id="product"
        overline="07 Components"
        title="Product components"
        lede="The pieces only this product has: employees, tasks, money, handoffs and interventions. Each is built from the core components and the status system, with the same data everywhere it appears."
      >
        <ProductSections />
      </Group>

      <Group
        id="states"
        overline="05 Status"
        title="Status system"
        lede="The engine tracks many precise states; people see five. Each agent state has one color, one glyph and one word, drawn the same way on the floor, in lists and on cards, and each one says what you can do next."
      >
        <StateSections />
      </Group>
    </div>
  );
}

// ---- Core components ---------------------------------------------------------------------------

function ButtonsSection() {
  const [pressed, setPressed] = createSignal(false);
  return (
    <Section id="buttons" title="Buttons" lede="Hover or tab through a row to see the hover fill and the focus ring. Busy buttons keep their width and ignore clicks.">
      <div class="table-wrap">
        <table class="table dsg-table">
          <thead>
            <tr>
              <th scope="col">Variant</th>
              <th scope="col">Default</th>
              <th scope="col">Busy</th>
              <th scope="col">Disabled</th>
              <th scope="col">Use for</th>
            </tr>
          </thead>
          <tbody>
            <For each={BUTTONS}>
              {(b) => (
                <tr>
                  <th scope="row" class="dsg-table__name">
                    {b.name}
                    <span class="mono">btn--{b.variant}</span>
                  </th>
                  <td>
                    <Button variant={b.variant} onClick={() => sample(b.label)}>
                      {b.label}
                    </Button>
                  </td>
                  <td>
                    <Button variant={b.variant} busy>
                      {b.label}
                    </Button>
                  </td>
                  <td>
                    <Button variant={b.variant} disabled>
                      {b.label}
                    </Button>
                  </td>
                  <td class="dsg-muted">{b.use}</td>
                </tr>
              )}
            </For>
          </tbody>
        </table>
      </div>
      <div class="dsg-specs">
        <Spec label="Sizes" note="26 · 32 · 36 · 40 px">
          <Button size="xs" variant="primary">
            Assign
          </Button>
          <Button size="sm" variant="primary">
            Assign
          </Button>
          <Button variant="primary">Assign</Button>
          <Button size="lg" variant="primary">
            Assign
          </Button>
        </Spec>
        <Spec label="With icons" note="Leading icon, 16 px, 6 px gap">
          <Button variant="primary" icon="hire">
            Hire agent
          </Button>
          <Button trailingIcon="next">Next step</Button>
          <Button variant="decision" icon="play">
            Resume all
          </Button>
        </Spec>
        <Spec label="Icon buttons" note="Icon buttons always carry an accessible name">
          <IconButton icon="pause" label="Pause all" variant="secondary" />
          <IconButton icon="tap" label="Tap on the shoulder" variant="secondary" />
          <IconButton icon="zoom-in" label="Zoom in" variant="secondary" pressed={pressed()} onClick={() => setPressed(!pressed())} />
          <IconButton icon="settings" label="Settings" />
          <IconButton icon="close" label="Close" size="sm" />
        </Spec>
        <Spec label="Links">
          <LinkButton onClick={() => sample('Open the library')}>Open the library</LinkButton>
          <LinkButton muted onClick={() => sample('Show older')}>
            Show older
          </LinkButton>
        </Spec>
      </div>
    </Section>
  );
}

function FieldsSection() {
  const [name, setName] = createSignal('Kai');
  const [cap, setCap] = createSignal('0.00');
  const [category, setCategory] = createSignal('engineering/security');
  const [query, setQuery] = createSignal('');
  const [note, setNote] = createSignal('Use Zustand for board state instead of Redux.');
  const capError = () => (parseMoney(cap()) > 0 ? null : 'Set a cap above $0.00');
  return (
    <Section
      id="fields"
      title="Text fields"
      lede="A label above, a hint or an error below. Focus draws a blue border and a 3 px soft ring; an error replaces the hint and is read with the field."
    >
      <div class="dsg-grid">
        <Field label="Name" hint="Shown on the desk and on cards">
          {(f) => <TextInput id={f.id} aria-describedby={f.describedBy} value={name()} onInput={(e) => setName(e.currentTarget.value)} />}
        </Field>
        <Field label="Budget cap" hint="The office pauses at this amount" error={capError()}>
          {(f) => <MoneyInput id={f.id} value={cap()} onInput={setCap} invalid={f.invalid} describedBy={f.describedBy} />}
        </Field>
        <Field label="Branch" hint="Set by the office" muted>
          {(f) => <TextInput id={f.id} aria-describedby={f.describedBy} value="ai-office/task-saas-mvp" mono disabled />}
        </Field>
        <Field label="Category">
          {(f) => (
            <Select
              id={f.id}
              value={category()}
              onChange={setCategory}
              options={[
                { value: 'engineering/security', label: 'Engineering / Security' },
                { value: 'engineering/frontend', label: 'Engineering / Frontend' },
                { value: 'design', label: 'Design' },
              ]}
            />
          )}
        </Field>
        <div class="field">
          <span class="field__label" aria-hidden="true">
            Search
          </span>
          <SearchInput value={query()} onInput={setQuery} placeholder="Search tasks and people" label="Search tasks and people" />
        </div>
        <Field label="Directive" hint="Read by the agent at its next step">
          {(f) => <TextArea id={f.id} aria-describedby={f.describedBy} rows={3} value={note()} onInput={(e) => setNote(e.currentTarget.value)} />}
        </Field>
      </div>
    </Section>
  );
}

function SelectionSection() {
  const [search, setSearch] = createSignal(true);
  const [browser, setBrowser] = createSignal(false);
  const [append, setAppend] = createSignal(true);
  const [effort, setEffort] = createSignal<'high' | 'balanced'>('high');
  const [on, setOn] = createSignal(true);
  const [off, setOff] = createSignal(false);
  const [gate, setGate] = createSignal(true);
  const [merge, setMerge] = createSignal(true);
  const [access, setAccess] = createSignal<'none' | 'read' | 'write'>('read');
  const [warn, setWarn] = createSignal(80);
  const [streams, setStreams] = createSignal(4);
  const [chip, setChip] = createSignal<'all' | 'idle' | 'needs'>('all');
  const [provider, setProvider] = createSignal<'openrouter' | 'local'>('openrouter');
  return (
    <Section id="selection" title="Selection" lede="Checkboxes for independent options, radios and segments for one of a few, switches for settings that apply at once.">
      <div class="dsg-specs">
        <Spec label="Checkbox" column>
          <Checkbox checked={search()} onChange={setSearch} label="Code search" />
          <Checkbox checked={browser()} onChange={setBrowser} label="Browser preview" />
          <Checkbox checked={append()} onChange={setAppend} label="Add the note to ARCHITECTURE.md" decision />
        </Spec>
        <Spec label="Radio" column>
          <div role="radiogroup" aria-label="Reasoning effort" class="col" style={{ gap: '8px' }}>
            <Radio name="dsg-effort" checked={effort() === 'high'} onSelect={() => setEffort('high')} label="High reasoning" />
            <Radio name="dsg-effort" checked={effort() === 'balanced'} onSelect={() => setEffort('balanced')} label="Balanced" />
          </div>
        </Spec>
        <Spec label="Switch" column>
          <span class="dsg-inline">
            <Switch checked={on()} onChange={setOn} labelledBy="dsg-sw-on" />
            <span id="dsg-sw-on">On</span>
          </span>
          <span class="dsg-inline">
            <Switch checked={off()} onChange={setOff} labelledBy="dsg-sw-off" />
            <span id="dsg-sw-off">Off</span>
          </span>
          <span class="dsg-inline">
            <Switch checked={gate()} onChange={setGate} labelledBy="dsg-sw-gate" decision />
            <span id="dsg-sw-gate">Gate on (decision)</span>
          </span>
        </Spec>
        <Spec label="Segmented">
          <Segmented
            label="Workspace access"
            value={access()}
            onChange={setAccess}
            options={[
              { value: 'none', label: 'None' },
              { value: 'read', label: 'Read' },
              { value: 'write', label: 'Read & write' },
            ]}
          />
        </Spec>
        <Spec label="Slider" note="Warn at a share of the cap">
          <span class="dsg-inline" style={{ 'min-width': '240px' }}>
            <Slider value={warn()} min={50} max={95} step={5} onInput={setWarn} label="Warn at" valueText={`${warn()}% of the cap`} />
            <span class="num-mono">{warn()}%</span>
          </span>
        </Spec>
        <Spec label="Stepper">
          <Stepper value={streams()} min={1} max={8} onChange={setStreams} label="Parallel streams" />
        </Spec>
        <Spec label="Filter chips">
          <FilterChips
            label="Filter the team"
            value={chip()}
            onChange={setChip}
            options={[
              { value: 'all', label: 'All', count: 9 },
              { value: 'idle', label: 'Idle', count: 2 },
              { value: 'needs', label: 'Needs you', count: 1 },
            ]}
          />
        </Spec>
        <Spec label="Switch row" wide>
          <SwitchRow
            id="dsg-merge"
            title="Merge after QA"
            description="Each task branch merges into the project branch as soon as QA passes it."
            checked={merge()}
            onChange={setMerge}
          />
        </Spec>
        <Spec label="Choice cards" wide>
          <div class="dsg-grid" role="radiogroup" aria-label="Model provider">
            <ChoiceCard
              name="dsg-provider"
              value="openrouter"
              checked={provider() === 'openrouter'}
              onSelect={() => setProvider('openrouter')}
              title="OpenRouter"
              description="One key, many models"
              trailing={<Tag tone="info" size="sm">Recommended</Tag>}
            />
            <ChoiceCard
              name="dsg-provider"
              value="local"
              checked={provider() === 'local'}
              onSelect={() => setProvider('local')}
              title="Local model"
              description="Free and offline"
            />
          </div>
        </Spec>
      </div>
    </Section>
  );
}

function NavigationSection() {
  const [top, setTop] = createSignal('office');
  const [tab, setTab] = createSignal<'all' | 'needs' | 'security'>('all');
  const [step, setStep] = createSignal(2);
  const STEPS = ['Identity', 'Prompt', 'Routing', 'Tools', 'Model'];
  return (
    <Section id="navigation" title="Navigation" lede="Top bar tabs move between pages, underline tabs between views of one page, step tabs through the Hire wizard. Arrow keys move along a tab row.">
      <div class="dsg-specs">
        <Spec label="Top bar tabs" wide>
          <nav class="topbar__nav" aria-label="Sample top bar">
            <For each={[['office', 'Office'], ['board', 'Board'], ['library', 'Library'], ['costs', 'Costs']] as const}>
              {([key, label]) => (
                <a
                  href={hashHref('/__ds')}
                  class="topbar__tab"
                  aria-current={top() === key ? 'page' : undefined}
                  onClick={(e) => {
                    e.preventDefault();
                    setTop(key);
                  }}
                >
                  {label}
                </a>
              )}
            </For>
          </nav>
        </Spec>
        <Spec label="Underline tabs" wide>
          <div class="col" style={{ gap: '10px', width: '100%' }}>
            <UnderlineTabs
              idPrefix="dsg-tabs"
              label="Alert filter"
              value={tab()}
              onChange={setTab}
              options={[
                { value: 'all', label: 'All', count: 6 },
                { value: 'needs', label: 'Needs you', count: 3 },
                { value: 'security', label: 'Security', count: 1 },
              ]}
            />
            <div {...tabPanelProps('dsg-tabs', tab())} class="dsg-muted">
              {tab() === 'all' ? 'Six open alerts, newest first.' : tab() === 'needs' ? 'Three decisions are yours.' : 'One blocked command.'}
            </div>
          </div>
        </Spec>
        <Spec label="Step tabs" wide>
          <StepTabs label="Hire steps" current={step()} onChange={setStep} steps={STEPS.map((label, i) => ({ n: i + 1, label, done: i + 1 < step() }))} />
        </Spec>
      </div>
    </Section>
  );
}

function FeedbackSection() {
  return (
    <Section id="feedback" title="Feedback" lede="Tags carry one state each, notices explain, meters show how much is used. Toasts confirm what just happened and offer an Undo.">
      <div class="dsg-specs">
        <Spec label="Tags" wide>
          <For each={TAGS}>{([tone, label]) => <Tag tone={tone}>{label}</Tag>}</For>
          <Tag tone="neutral" size="sm" mono>
            TSK-108
          </Tag>
          <Tag tone="decision" size="sm" icon="lock">
            Locked
          </Tag>
        </Spec>
        <Spec label="Toasts" note="Bottom centre; an Undo keeps the toast up for 8 seconds">
          <Button size="sm" onClick={() => toast({ text: 'Sara hired · desk ready in the east wing', undo: () => toast('Hire undone') })}>
            With Undo
          </Button>
          <Button size="sm" onClick={() => toast({ text: 'Gate approved. The build starts now.', tone: 'success' })}>
            Success
          </Button>
          <Button size="sm" onClick={() => toast({ text: 'Could not reach the office service.', tone: 'error' })}>
            Error
          </Button>
        </Spec>
        <Spec label="Tooltip">
          <span class="tooltip" role="tooltip">
            <span class="num-mono">14:06 · $0.96</span>&nbsp;spent
          </span>
        </Spec>
        <Spec label="Inline notices" wide column>
          <For each={NOTICES}>
            {(n) => (
              <Notice tone={n.tone} title={n.title} action={n.tone === 'decision' ? <Button size="sm" variant="decision">Review the gate</Button> : undefined}>
                {n.text}
              </Notice>
            )}
          </For>
        </Spec>
        <Spec label="Meters" wide column>
          <For each={METERS}>
            {(m) => (
              <div class="dsg-meter">
                <span class="dsg-meter__label">{m.label}</span>
                <Meter value={m.value} tone={m.tone} label={m.label} />
              </div>
            )}
          </For>
          <div class="dsg-meter">
            <span class="dsg-meter__label">Thin · 64%</span>
            <Meter value={0.64} thin />
          </div>
        </Spec>
        <Spec label="Skeleton" column>
          <Skeleton width="220px" height="20px" />
          <Skeleton width="320px" />
          <Skeleton width="260px" />
        </Spec>
        <Spec label="Legend dots">
          <For each={BOARD_COLUMNS}>
            {(c) => (
              <span class="dsg-inline">
                <Dot color={c.dot} />
                {c.label}
              </span>
            )}
          </For>
        </Spec>
      </div>
    </Section>
  );
}

function OverlaysSection() {
  const [open, setOpen] = createSignal<'none' | 'dialog' | 'confirm' | 'drawer'>('none');
  const [anchor, setAnchor] = createSignal<HTMLElement | null>(null);
  const close = () => setOpen('none');
  return (
    <Section
      id="overlays"
      title="Dialogs and overlays"
      lede="Title says what happens, body says the consequence, the confirm button repeats the verb. Escape and the close icon cancel; focus starts on the safe choice and returns to the trigger."
    >
      <div class="dsg-specs">
        <Spec label="Open one">
          <Button onClick={() => setOpen('dialog')}>Dialog</Button>
          <Button variant="danger" onClick={() => setOpen('confirm')}>
            Dismiss Theo…
          </Button>
          <Button onClick={() => setOpen('drawer')}>Drawer</Button>
          <Button aria-expanded={anchor() ? 'true' : 'false'} onClick={(e) => setAnchor(anchor() ? null : e.currentTarget)}>
            Popover
          </Button>
        </Spec>
      </div>

      <Show when={open() === 'dialog'}>
        <Dialog
          title="Raise the cap"
          subtitle="Task Management SaaS MVP · $5.00 now"
          size="small"
          onClose={close}
          footer={
            <>
              <Button variant="plain" onClick={close}>
                Cancel
              </Button>
              <Button
                variant="decision"
                onClick={() => {
                  close();
                  sample('Cap raised to $10.00');
                }}
              >
                Raise to $10.00
              </Button>
            </>
          }
        >
          <p class="dsg-dialog-text">Agents paused at the cap resume at their next step. Sam warns you again at 80% of the new cap.</p>
        </Dialog>
      </Show>
      <Show when={open() === 'confirm'}>
        <ConfirmDialog
          title="Dismiss Theo?"
          body="TSK-117 returns to the backlog and Theo’s desk is cleared. Theo’s prompt stays in your templates."
          confirmLabel="Dismiss Theo"
          cancelLabel="Keep Theo"
          tone="danger"
          onCancel={close}
          onConfirm={() => {
            close();
            sample('Theo dismissed');
          }}
        />
      </Show>
      <Show when={open() === 'drawer'}>
        <Drawer
          label="Kai’s desk"
          width="narrow"
          onClose={close}
          head={
            <div class="dsg-drawer-head">
              <AgentAvatar name="Kai" tint={AGENTS.kai.avatar_tint} state="working" size={36} />
              <div class="grow" style={{ 'min-width': '0' }}>
                <strong>Kai</strong>
                <div class="dsg-muted ellipsis">Frontend Developer · TSK-111</div>
              </div>
              <IconButton icon="close" label="Close" onClick={close} iconSize={20} />
            </div>
          }
          footer={
            <Button variant="primary" onClick={close}>
              Done
            </Button>
          }
        >
          <p class="dsg-dialog-text">Drawers slide in from the right over a 16% scrim: 560 px for the inspector, 460 px for taps and alerts.</p>
        </Drawer>
      </Show>
      <Show when={anchor()}>
        {(el) => (
          <Popover anchor={el()} label="Reassign TSK-108" onClose={() => setAnchor(null)} placement="bottom-start" width={240}>
            <div class="col" style={{ gap: '2px' }}>
              <For each={[AGENTS.kai, AGENTS.lena, AGENTS.omar]}>
                {(a) => (
                  <button
                    type="button"
                    class="menu-item"
                    onClick={() => {
                      setAnchor(null);
                      sample(`Reassigned to ${a.name}`);
                    }}
                  >
                    <Initial name={a.name} tint={a.avatar_tint} />
                    {a.name}
                    <span class="menu-item__meta">{shortRole(a)}</span>
                  </button>
                )}
              </For>
            </div>
          </Popover>
        )}
      </Show>
    </Section>
  );
}

function TableSection() {
  const rows = [TASKS.t104, TASKS.t107, TASKS.t111, TASKS.t108];
  return (
    <Section id="table" title="Table and empty state" lede="Tables for ledgers and history: a quiet head, dividers between rows, numbers right-aligned in mono. An empty state says what will appear and who fills it.">
      <div class="dsg-split">
        <div class="table-wrap">
          <table class="table">
            <thead>
              <tr>
                <th scope="col">Task</th>
                <th scope="col">Owner</th>
                <th scope="col" class="num">
                  Cost
                </th>
              </tr>
            </thead>
            <tbody>
              <For each={rows}>
                {(t) => (
                  <tr>
                    <td>
                      <span class="mono">{t.key}</span> {t.title}
                    </td>
                    <td>{Object.values(AGENTS).find((a) => a.id === t.assigned_agent_id)?.name ?? '—'}</td>
                    <td class="num">{money(t.spent_usd)}</td>
                  </tr>
                )}
              </For>
            </tbody>
          </table>
        </div>
        <EmptyState icon="alerts" title="Nothing needs you">
          Sam checks the floor every 2 seconds and will tell you first.
        </EmptyState>
      </div>
    </Section>
  );
}

// ---- Product components ------------------------------------------------------------------------

function ProductSections() {
  const data = sampleOffice();
  const atGate = officeAtGate();
  const [selected, setSelected] = createSignal<string | null>(AGENTS.kai.id);
  const [busy, setBusy] = createSignal<{ id: string; kind: string } | null>(null);
  const [scope, setScope] = createSignal<'task' | 'rules'>('task');
  const team = [AGENTS.kai, AGENTS.ravi, AGENTS.lena, AGENTS.omar, AGENTS.theo, AGENTS.sam];
  const cards = [TASKS.t111, TASKS.t108, TASKS.t104, TASKS.t112, TASKS.t114, TASKS.t113, TASKS.t117].map((t) => taskCardModel(data, t, 3));
  const gateCard = taskCardModel(atGate, atGate.tasks.tsk_105, 3);
  const gauges: readonly (readonly [BudgetState, number])[] = [
    ['LIVE', 1.42],
    ['WARNING', 4.12],
    ['FROZEN', 5],
  ];
  const onAlert = (req: AlertActionRequest) => {
    setBusy({ id: req.alert.id, kind: req.action.kind });
    window.setTimeout(() => {
      setBusy(null);
      sample(req.action.kind === 'APPROVE' && req.always ? 'Always allow' : req.action.label);
    }, 700);
  };

  return (
    <>
      <Section id="agent-row" title="AgentRow" lede="Token, name, role, current work, state and cost. Opens the desk inspector.">
        <div class="dsg-split">
          <Spec label="Team list" column>
            <div class="dsg-list">
              <For each={team}>
                {(a) => (
                  <AgentRow
                    agent={a}
                    role={shortRole(a)}
                    activity={agentActivity(data, a, now())}
                    cost={agentSpend(data, a.id)}
                    selected={selected() === a.id}
                    onClick={() => setSelected(a.id)}
                  />
                )}
              </For>
            </div>
          </Spec>
          <div class="col" style={{ gap: '16px' }}>
            <Spec label="Compact (Main side panel)" column>
              <div class="dsg-list">
                <For each={[AGENTS.kai, AGENTS.mia]}>
                  {(a) => <AgentRow compact agent={a} role={shortRole(a)} activity={agentActivity(data, a, now())} />}
                </For>
              </div>
            </Spec>
            <Spec label="Tokens" note="24 table · 32 list · 46 floor, with the state ring">
              <AgentAvatar name="Kai" tint={AGENTS.kai.avatar_tint} state="working" size={24} />
              <AgentAvatar name="Kai" tint={AGENTS.kai.avatar_tint} state="working" size={32} />
              <AgentAvatar name="Kai" tint={AGENTS.kai.avatar_tint} state="working" size={46} halo />
              <AgentAvatar name="Theo" tint={AGENTS.theo.avatar_tint} state="paused" size={46} dim />
            </Spec>
            <Spec label="Status pills">
              <For each={VISIBLE_STATES}>{(v) => <StatusPill state={v} />}</For>
              <StatusDotPill state="working" label="Working · coding" />
            </Spec>
          </div>
        </div>
      </Section>

      <Section id="task-card" title="TaskCard" lede="ID, priority, title, owner, one tag, time and cost. Drag to reprioritize or reassign; the link under the owner is the next thing to do.">
        <div class="dsg-cards">
          <For each={[...cards, gateCard]}>
            {(m) => <TaskCard model={m} now={now()} onOpen={() => sample(`Open ${m.task.key}`)} onLink={(action) => sample(`${m.task.key}: ${action}`)} />}
          </For>
        </div>
      </Section>

      <Section id="money" title="BudgetGauge · Pipeline" lede="The top bar’s cost ticker, and the phase strip above the floor.">
        <div class="dsg-specs">
          <Spec label="BudgetGauge" wide>
            <For each={gauges}>
              {([state, spent]) => <BudgetGauge gauge={budgetGauge(sampleOffice({ budget: budget(state, spent) }))} onClick={(e) => e.preventDefault()} />}
            </For>
          </Spec>
          <Spec label="Pipeline · building" wide>
            <PipelineStrip steps={pipeline(data)} />
          </Spec>
          <Spec label="Pipeline · a gate waits for you" wide note="The waiting gate is a button that opens it">
            <PipelineStrip steps={pipeline(atGate)} onGate={() => sample('Open the blueprint gate')} />
          </Spec>
          <Spec label="Pipeline · paused" wide note="Done steps are blue checks, the current step a filled ring, upcoming steps an empty ring, and your gates violet diamonds.">
            <PipelineStrip steps={pipeline(data)} frozen />
          </Spec>
        </div>
      </Section>

      <Section id="alert" title="ScrumAlert" lede="What happened, why it matters, and at most two actions. One card per severity, as the alerts drawer stacks them.">
        <div class="dsg-alerts">
          <For each={ALERTS}>
            {(a) => <AlertCard alert={a} data={data} busy={busy()?.id === a.id ? busy()!.kind : null} onAction={onAlert} />}
          </For>
          <Spec label="Compact (side panel)" column>
            <AlertCard alert={ALERTS[0]} data={data} compact onAction={onAlert} />
          </Spec>
        </div>
      </Section>

      <Section id="handoff" title="HandoffPacket · DefectReport" lede="What travels between desks: summary, files touched, proof it works, open questions. A defect report is attached to every rejection and walked back to the exact sender.">
        <div class="dsg-split">
          <Spec label="HandoffPacket" column>
            <HandoffPacketView handoff={HANDOFF} data={data} />
          </Spec>
          <div class="col" style={{ gap: '16px' }}>
            <Spec label="DefectReport" column>
              <DefectReportView report={DEFECT} fromName="Mia" toName="Ravi" rework="Rework 3/3" />
            </Spec>
            <Spec label="DefectReport on a wash" column>
              <DefectReportView report={DEFECT} fromName="Mia" toName="Ravi" rework="Rework 3/3" wash />
            </Spec>
          </div>
        </div>
      </Section>

      <Section id="stream" title="LiveStream" lede="Reasoning and code edits as they stream, flushed 30 times a second. Added lines are green, removed lines red, hunks blue.">
        <div class="dsg-split">
          <SampleStream />
          <Notice tone="info" title="A sample, not a live agent">
            The gallery plays a canned edit. On the floor the same view reads Kai’s stream from the office service.
          </Notice>
        </div>
      </Section>

      <Section id="tap" title="ShoulderTap · Consult" lede="Your directive to a paused agent, and agents asking each other.">
        <div class="dsg-split">
          <Spec label="Shoulder tap" column>
            <div class="directive-card dsg-tap">
              <span class="dsg-inline">
                <Initial name="Kai" tint={AGENTS.kai.avatar_tint} />
                <strong>You → Kai</strong>
                <span class="grow" />
                <Tag tone="decision" size="sm">
                  Paused
                </Tag>
              </span>
              <p class="bubble bubble--you">Use Zustand for board state instead of Redux.</p>
              <div role="radiogroup" aria-label="How long the directive applies" class="col" style={{ gap: '6px' }}>
                <Radio name="dsg-scope" checked={scope() === 'task'} onSelect={() => setScope('task')} label="This task only" />
                <Radio name="dsg-scope" checked={scope() === 'rules'} onSelect={() => setScope('rules')} label="Add to Kai’s rules" />
              </div>
              <span>
                <Button variant="decision" icon="play" onClick={() => sample('Kai resumes')}>
                  Resume Kai
                </Button>
              </span>
            </div>
          </Spec>
          <Spec label="Consult" column>
            <div class="dsg-consult">
              <Initial name="Kai" tint={AGENTS.kai.avatar_tint} />
              <div class="col" style={{ gap: '4px' }}>
                <p class="bubble">
                  Omar, is <span class="mono">task.status</span> an enum?
                </p>
                <span class="dsg-muted">Kai → Omar · consult, no handoff</span>
              </div>
            </div>
            <div class="dsg-consult">
              <Initial name="Omar" tint={AGENTS.omar.avatar_tint} />
              <div class="col" style={{ gap: '4px' }}>
                <p class="bubble">Yes: nine values, BACKLOG through DONE. API_CONTRACTS.md lists them.</p>
                <span class="dsg-muted">Omar → Kai · answered in 4 s</span>
              </div>
            </div>
          </Spec>
        </div>
      </Section>

      <Section id="stat" title="StatTile" lede="Label, figure, unit, one line of context. Optional meter.">
        <div class="dsg-tiles">
          <StatTile label="Spent" figure="$1.42" unit="of $5.00" meter={{ value: 0.284, tone: 'running' }} context="$4.56/h right now" />
          <StatTile label="Projected at finish" figure="$2.60–3.10" context="Inside the cap" contextTone="success" />
          <StatTile label="Spent" figure="$4.12" unit="of $5.00" meter={{ value: 0.824, tone: 'soft_cap' }} context="Past the 80% warning" contextTone="warning" />
          <StatTile label="Spent" figure="$5.00" unit="of $5.00" meter={{ value: 1, tone: 'frozen' }} context="Paused at the cap" contextTone="error" />
        </div>
      </Section>
    </>
  );
}

/** The mini live stream's look, playing a canned edit (no daemon needed). */
function SampleStream() {
  const [tab, setTab] = createSignal<'code' | 'think'>('code');
  const [shown, setShown] = createSignal(0);
  const total = STREAM_SAMPLE.lines.length;
  let timer: number | undefined;
  const play = () => {
    window.clearInterval(timer);
    setShown(0);
    timer = window.setInterval(() => {
      if (shown() >= total) window.clearInterval(timer);
      else setShown(shown() + 1);
    }, 450);
  };
  onMount(play);
  onCleanup(() => window.clearInterval(timer));
  const streaming = () => shown() < total;
  const lines = () =>
    tab() === 'code'
      ? STREAM_SAMPLE.lines.slice(0, shown()).map((text) => ({ text, kind: lineKind(text) }))
      : STREAM_SAMPLE.thoughts
          .slice(0, Math.max(1, Math.ceil((shown() / total) * STREAM_SAMPLE.thoughts.length)))
          .map((text) => ({ text: `› ${text}`, kind: 'thought' as const }));
  return (
    <div class="col" style={{ gap: '10px', 'min-width': '0' }}>
      <div class="row row--between">
        <span class="overline">Live work</span>
        <span class="dsg-inline">
          <div role="tablist" aria-label="Live work view" class="dsg-stream-tabs">
            <For each={[['code', 'Code'], ['think', 'Reasoning']] as const}>
              {([key, label]) => (
                <button type="button" role="tab" aria-selected={tab() === key ? 'true' : 'false'} onClick={() => setTab(key)}>
                  {label}
                </button>
              )}
            </For>
          </div>
          <IconButton icon="undo" label="Replay the sample" size="sm" onClick={play} />
        </span>
      </div>
      <div class="stream" role="log" aria-live="off" aria-label={`${tab() === 'code' ? STREAM_SAMPLE.path : 'Reasoning'}, sample`}>
        <div class="stream__head">
          <span class="stream__path">{tab() === 'code' ? STREAM_SAMPLE.path : 'Reasoning · live'}</span>
          <span class="stream__state" data-idle={streaming() ? 'false' : 'true'}>
            <i aria-hidden="true" />
            {streaming() ? 'Streaming · 38 tok/s' : 'Quiet'}
          </span>
        </div>
        <div class="stream__lines">
          <For each={lines()}>{(l) => <span data-kind={l.kind}>{l.text}</span>}</For>
          <span>
            <span class="caret" aria-hidden="true" />
          </span>
        </div>
      </div>
    </div>
  );
}

// ---- Status system -----------------------------------------------------------------------------

function StateSections() {
  const engineStates = (v: VisibleState) =>
    Object.entries(AGENT_STATE_TO_VISIBLE)
      .filter(([, x]) => x === v)
      .map(([k]) => k);
  const columnStates = (c: BoardColumn) =>
    Object.entries(TASK_STATUS_TO_COLUMN)
      .filter(([, x]) => x === c)
      .map(([k]) => k);
  return (
    <>
      <Section id="agent-states" title="Agent states" lede="Five states people see, each mapped from the engine’s precise ones, with what the floor shows and what you can do.">
        <div class="table-wrap">
          <table class="table dsg-table">
            <thead>
              <tr>
                <th scope="col">State</th>
                <th scope="col">Engine states</th>
                <th scope="col">On the floor</th>
                <th scope="col">You can</th>
              </tr>
            </thead>
            <tbody>
              <For each={VISIBLE_STATES}>
                {(v) => (
                  <tr>
                    <th scope="row">
                      <span class="dsg-state">
                        <AgentAvatar name="Kai" tint={AGENTS.kai.avatar_tint} state={v} size={32} halo dim={v === 'paused'} />
                        <span class="col" style={{ gap: '4px', 'align-items': 'flex-start' }}>
                          <StatusPill state={v} />
                          <span class="dsg-muted">{AGENT_STATES[v].meaning}</span>
                        </span>
                      </span>
                    </th>
                    <td>
                      <span class="dsg-codes">
                        <For each={engineStates(v)}>{(s) => <code class="mono">{s}</code>}</For>
                      </span>
                    </td>
                    <td class="dsg-muted">{AGENT_STATES[v].floor}</td>
                    <td>{AGENT_STATES[v].actions}</td>
                  </tr>
                )}
              </For>
            </tbody>
          </table>
        </div>
      </Section>

      <Section id="lifecycle" title="Task lifecycle" lede="Nine engine states, six board columns.">
        <div class="dsg-columns">
          <For each={BOARD_COLUMNS}>
            {(c) => (
              <div class="dsg-column">
                <span class="dsg-inline">
                  <Dot color={c.dot} />
                  <strong>{c.label}</strong>
                </span>
                <span class="dsg-codes">
                  <For each={columnStates(c.key)}>{(s) => <code class="mono">{s}</code>}</For>
                </span>
                <span class="dsg-muted">{COLUMN_COPY[c.key].desc}</span>
                <Show when={COLUMN_COPY[c.key].tag}>
                  {(t) => (
                    <span>
                      <Tag tone={t()[0]} size="sm">
                        {t()[1]}
                      </Tag>
                    </span>
                  )}
                </Show>
              </div>
            )}
          </For>
        </div>
        <p class="dsg-note">
          A rejected task goes back to whoever sent it with <span class="mono">rework_count + 1</span> and a red “Rework n/3” tag. At the limit it
          moves to Blocked and the agent turns to Error. A task waiting on you keeps its column and gains a violet “Needs you” tag.
        </p>
      </Section>

      <Section id="severity" title="Alert severity" lede="Five severities, from work stopped to good to know. The alerts drawer sorts by severity, then by time.">
        <div class="table-wrap">
          <table class="table dsg-table">
            <tbody>
              <For each={SEVERITIES}>
                {(s) => (
                  <tr>
                    <th scope="row">
                      <SeverityTag severity={s.severity} />
                    </th>
                    <td>
                      <strong>{s.when}</strong>
                    </td>
                    <td class="dsg-muted">{s.what}</td>
                  </tr>
                )}
              </For>
            </tbody>
          </table>
        </div>
      </Section>

      <Section id="budget-states" title="Budget states" lede="The gauge as the top bar draws it in each state of the project budget.">
        <div class="dsg-budgets">
          <For each={BUDGET_STATES}>
            {(b) => (
              <div class="dsg-budget">
                <BudgetGauge gauge={budgetGauge(sampleOffice({ budget: budget(b.state, b.spent) }))} onClick={(e) => e.preventDefault()} />
                <span>
                  <strong>{b.name}.</strong> <span class="dsg-muted">{b.desc}</span>
                </span>
              </div>
            )}
          </For>
        </div>
      </Section>
    </>
  );
}
