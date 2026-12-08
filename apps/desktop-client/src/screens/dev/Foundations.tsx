// Dev-only foundations gallery: the visual check for plan step P0.4. It mirrors the
// DS-Color, DS-Type, DS-Icons and DS-States artboards using only tokens.css, icons.ts and
// status.ts, in both themes. The component gallery itself is at `/__ds`.
import { For, createMemo, createSignal, onCleanup } from 'solid-js';
import { LogoMark } from '../../components/shell/LogoMark';
import { Icon, RoleBadge, StatusGlyph, StatusPill } from '../../design/Icon';
import { ICONS, ROLE_GLYPHS, type IconName, type RoleKey } from '../../design/icons';
import { STATUS, VISIBLE_STATES, statusVar, type VisibleState } from '../../design/status';
import { applyTheme, theme as appTheme } from '../../stores/ui';
import './Foundations.css';

type Theme = 'day' | 'night';

const NEUTRALS: readonly (readonly [string, string])[] = [
  ['canvas', 'App and floor background'],
  ['surface', 'Cards, panels, dialogs'],
  ['surface-subtle', 'Code blocks, table heads'],
  ['surface-muted', 'Selected tab, chips'],
  ['divider', 'Rows inside a card'],
  ['border', 'Card and panel edges'],
  ['border-strong', 'Secondary buttons'],
  ['border-control', 'Inputs, switches off'],
  ['ink', 'Primary text, dark buttons'],
  ['ink-secondary', 'Body copy, labels'],
  ['ink-muted', 'Meta, captions, axes'],
];

const ACTIONS: readonly (readonly [string, string])[] = [
  ['action', 'Primary buttons, selection'],
  ['action-ink', 'Links, active labels'],
  ['action-strong', 'Pressed, emphasis bars'],
  ['action-subtle', 'Selected rows, done steps'],
  ['action-track', 'Meter and progress tracks'],
  ['decision', 'Approve, gates, overrides'],
  ['decision-ink', 'Gate labels and badges'],
  ['decision-subtle', 'Gate chips, step numbers'],
  ['danger', 'Dismiss, delete'],
  ['danger-border', 'Critical alert edges'],
];

const TINTS = ['sky', 'lavender', 'pink', 'teal', 'sage', 'sand', 'rose', 'stone', 'navy'] as const;

// token, class, specimen, size · line · weight · tracking, used for (DS-Type "Scale")
const TYPE_SCALE: readonly (readonly [string, string, string, string, string])[] = [
  ['display', 't-display', 'Watching AI work', '48 / 54 · 600 · -0.02em', 'System and launch pages only'],
  ['title.xl', 't-title-xl', 'Set up your office', '30 / 36 · 600 · -0.02em', 'First-run and empty screens'],
  ['title.lg', 't-title-lg', 'Costs and budget', '24 / 30 · 600 · -0.01em', 'Page titles'],
  ['title.md', 't-title-md', 'Budget cap reached', '20 / 26 · 600', 'Dialog and drawer titles'],
  ['title.sm', 't-title-sm', 'Who works on it', '16 / 22 · 600', 'Card and section titles'],
  ['body.lg', 't-body-lg', '6 of 17 tasks are done and the front end is on track.', '15 / 23 · 400', 'Briefings and long reading'],
  ['body', 't-body', 'Agents can read and write only inside this folder.', '14 / 20 · 400', 'Default interface text'],
  ['body.sm', 't-body-sm', 'Hire a second Backend Dev', '13 / 19 · 500', 'Dense rows, buttons, tabs'],
  ['caption', 't-caption', 'Waiting on TSK-108 · idle 6 min', '12 / 16 · 400', 'Meta, helper text, secondary lines'],
  ['overline', 't-overline', 'Recommended next steps', '11 / 16 · 600 · 0.06em', 'Group labels above lists'],
  ['mono.md', 't-mono-md', '$1.42 / $5.00 · 18:40', '13 / 20 · 500', 'Gauges, tiles and timers'],
  ['mono.sm', 't-mono-sm', 'ai-office/task-108 · 14:10:05', '11.5 / 16 · 400', 'IDs, timestamps, paths, commands'],
];

const ICON_NAMES = Object.keys(ICONS) as IconName[];
const ROLE_KEYS = Object.keys(ROLE_GLYPHS) as RoleKey[];

export function Foundations() {
  const [theme, setTheme] = createSignal<Theme>(appTheme());
  const pick = (next: Theme) => {
    applyTheme(next);
    setTheme(next);
  };
  // Leave the app in the theme the person chose.
  onCleanup(() => applyTheme());
  // Re-read the resolved token values whenever the theme changes, so the gallery shows what renders.
  const tokenValue = createMemo(() => {
    theme();
    const style = getComputedStyle(document.documentElement);
    return (name: string) => style.getPropertyValue(`--${name}`).trim().toUpperCase();
  });

  return (
    <main class="fd">
      <header class="fd-head">
        <div class="fd-brand">
          <LogoMark />
          <span class="t-overline">Office Core DS v1.0 · Foundations (dev)</span>
        </div>
        <h1 class="t-display">A design system for watching AI work</h1>
        <p class="t-body-lg fd-lede">
          Tokens, type, icons and states as the app renders them. Compare with the DS-Color, DS-Type, DS-Icons and
          DS-States artboards in <span class="mono">design/</span>.
        </p>
        <div class="fd-theme" role="group" aria-label="Theme">
          <For each={['day', 'night'] as Theme[]}>
            {(t) => (
              <button type="button" aria-pressed={theme() === t} onClick={() => pick(t)}>
                <Icon name={t === 'day' ? 'info' : 'clock'} />
                {t === 'day' ? 'Day' : 'Night'}
              </button>
            )}
          </For>
        </div>
      </header>

      <section class="fd-card" aria-labelledby="fd-color">
        <h2 id="fd-color" class="t-title-md">Color</h2>
        <h3 class="t-overline">Neutrals</h3>
        <div class="fd-swatches">
          <For each={NEUTRALS}>{([token, use]) => <Swatch token={token} use={use} value={tokenValue()(token)} />}</For>
        </div>
        <h3 class="t-overline">Action and decision</h3>
        <div class="fd-swatches">
          <For each={ACTIONS}>{([token, use]) => <Swatch token={token} use={use} value={tokenValue()(token)} />}</For>
        </div>
        <h3 class="t-overline">Avatar tints</h3>
        <div class="fd-tints">
          <For each={TINTS}>
            {(tint) => (
              <span class="fd-tint">
                <span class="fd-tint-dot" style={{ background: `var(--tint-${tint})`, color: tint === 'navy' ? '#FFFFFF' : '#17181C' }}>
                  {tint[0].toUpperCase()}
                </span>
                <span class="fd-tint-name">{tint}</span>
              </span>
            )}
          </For>
        </div>
      </section>

      <section class="fd-card" aria-labelledby="fd-status">
        <h2 id="fd-status" class="t-title-md">Status</h2>
        <p class="t-caption">Always a colour, a glyph and a word, never colour alone.</p>
        <table class="fd-table">
          <thead>
            <tr>
              <th scope="col">State</th>
              <th scope="col">Ring</th>
              <th scope="col">Tint</th>
              <th scope="col">Ink on tint</th>
              <th scope="col">Desk screen</th>
              <th scope="col">Meaning</th>
            </tr>
          </thead>
          <tbody>
            <For each={VISIBLE_STATES}>
              {(state) => (
                <tr>
                  <th scope="row">
                    <StatusPill state={state} />
                  </th>
                  <StatusCell state={state} value={tokenValue()(state)} />
                  <StatusCell state={state} part="tint" value={tokenValue()(`${state}-tint`)} />
                  <StatusCell state={state} part="ink" value={tokenValue()(`${state}-ink`)} />
                  <StatusCell state={state} part="screen" value={tokenValue()(`${state}-screen`)} />
                  <td class="t-caption">{STATUS[state].meaning}</td>
                </tr>
              )}
            </For>
          </tbody>
        </table>
        <div class="fd-glyphs">
          <For each={VISIBLE_STATES}>
            {(state) => (
              <span class="fd-glyph">
                <StatusGlyph state={state} size={36} />
                <span class="t-body-sm">{STATUS[state].label}</span>
              </span>
            )}
          </For>
        </div>
      </section>

      <section class="fd-card" aria-labelledby="fd-type">
        <h2 id="fd-type" class="t-title-md">Typography</h2>
        <table class="fd-table">
          <thead>
            <tr>
              <th scope="col">Token</th>
              <th scope="col">Specimen</th>
              <th scope="col">Size · line · weight</th>
              <th scope="col">Used for</th>
            </tr>
          </thead>
          <tbody>
            <For each={TYPE_SCALE}>
              {([token, cls, sample, spec, use]) => (
                <tr>
                  <th scope="row" class="mono fd-token">
                    {token}
                  </th>
                  <td>
                    <span class={cls}>{sample}</span>
                  </td>
                  <td class="mono fd-spec">{spec}</td>
                  <td class="t-caption">{use}</td>
                </tr>
              )}
            </For>
          </tbody>
        </table>
      </section>

      <section class="fd-card" aria-labelledby="fd-icons">
        <h2 id="fd-icons" class="t-title-md">
          Interface icons <span class="t-caption">{ICON_NAMES.length} icons · shown at 24 px</span>
        </h2>
        <div class="fd-icons">
          <For each={ICON_NAMES}>
            {(name) => (
              <span class="fd-icon">
                <Icon name={name} size={24} label={name} />
                <span class="mono fd-icon-name">{name}</span>
              </span>
            )}
          </For>
        </div>
        <h3 class="t-overline">Role glyphs</h3>
        <div class="fd-roles">
          <For each={ROLE_KEYS}>
            {(key) => (
              <span class="fd-role">
                <RoleBadge role={key} />
                <span class="fd-role-text">
                  <span class="t-body-sm">{ROLE_GLYPHS[key].name}</span>
                  <span class="mono fd-icon-name">{key}</span>
                </span>
              </span>
            )}
          </For>
        </div>
      </section>
    </main>
  );
}

function Swatch(props: { token: string; use: string; value: string }) {
  return (
    <span class="fd-swatch">
      <span class="fd-chip" style={{ background: `var(--${props.token})` }} />
      <span class="mono fd-swatch-token">{props.token}</span>
      <span class="mono fd-swatch-value">{props.value}</span>
      <span class="fd-swatch-use">{props.use}</span>
    </span>
  );
}

function StatusCell(props: { state: VisibleState; part?: 'tint' | 'ink' | 'screen'; value: string }) {
  return (
    <td>
      <span class="fd-status-cell">
        <span class="fd-chip fd-chip-sm" style={{ background: statusVar(props.state, props.part) }} />
        <span class="mono fd-swatch-value">{props.value}</span>
      </span>
    </td>
  );
}
