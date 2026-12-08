import { For, Show, splitProps, type JSX } from 'solid-js';

/** A switch (40 × 24, knob 18). `decision` turns it violet: gates and ask-me rules. */
export function Switch(props: {
  checked: boolean;
  onChange: (checked: boolean) => void;
  label?: string;
  labelledBy?: string;
  describedBy?: string;
  decision?: boolean;
  disabled?: boolean;
  id?: string;
}) {
  return (
    <button
      id={props.id}
      type="button"
      role="switch"
      class={`switch${props.decision ? ' switch--decision' : ''}`}
      aria-checked={props.checked ? 'true' : 'false'}
      aria-label={props.labelledBy ? undefined : props.label}
      aria-labelledby={props.labelledBy}
      aria-describedby={props.describedBy}
      disabled={props.disabled}
      onClick={() => props.onChange(!props.checked)}
    >
      <span aria-hidden="true" />
    </button>
  );
}

/** A switch with a title and a description (Kickoff gates, Settings, Hire step 5). */
export function SwitchRow(props: {
  id: string;
  title: JSX.Element;
  description?: JSX.Element;
  checked: boolean;
  onChange: (checked: boolean) => void;
  decision?: boolean;
  disabled?: boolean;
  trailing?: JSX.Element;
  style?: JSX.CSSProperties;
}) {
  return (
    <div class="switch-row" style={props.style}>
      <div class="switch-row__text">
        <span id={`${props.id}-t`} class="switch-row__title">
          {props.title}
        </span>
        <Show when={props.description}>
          <span id={`${props.id}-d`} class="switch-row__desc">
            {props.description}
          </span>
        </Show>
      </div>
      {props.trailing}
      <Switch
        checked={props.checked}
        onChange={props.onChange}
        labelledBy={`${props.id}-t`}
        describedBy={props.description ? `${props.id}-d` : undefined}
        decision={props.decision}
        disabled={props.disabled}
      />
    </div>
  );
}

export interface SegmentOption<T extends string> {
  value: T;
  label: JSX.Element;
  disabled?: boolean;
  title?: string;
}

/** Segmented control (28 px buttons on #EFEDE7). */
export function Segmented<T extends string>(props: {
  options: readonly SegmentOption<T>[];
  value: T;
  onChange: (value: T) => void;
  label: string;
  size?: 'sm' | 'md';
  class?: string;
  disabled?: boolean;
}) {
  return (
    <span role="group" aria-label={props.label} class={`segmented${props.size === 'sm' ? ' segmented--sm' : ''} ${props.class ?? ''}`}>
      <For each={props.options}>
        {(o) => (
          <button
            type="button"
            aria-pressed={o.value === props.value ? 'true' : 'false'}
            disabled={props.disabled || o.disabled}
            title={o.title}
            onClick={() => props.onChange(o.value)}
          >
            {o.label}
          </button>
        )}
      </For>
    </span>
  );
}

export interface ChipOption<T extends string> {
  value: T;
  label: JSX.Element;
  count?: number;
}

/** Filter chips: 28 px pills; the pressed one is dark. */
export function FilterChips<T extends string>(props: {
  options: readonly ChipOption<T>[];
  value: T;
  onChange: (value: T) => void;
  label: string;
  size?: 'sm' | 'md';
}) {
  return (
    <span role="group" aria-label={props.label} class="chips">
      <For each={props.options}>
        {(o) => (
          <button
            type="button"
            class={`chip${props.size === 'sm' ? ' chip--sm' : ''}`}
            aria-pressed={o.value === props.value ? 'true' : 'false'}
            onClick={() => props.onChange(o.value)}
          >
            {o.label}
            <Show when={o.count !== undefined}>
              <span class="count">{o.count}</span>
            </Show>
          </button>
        )}
      </For>
    </span>
  );
}

/** Choice card: a radio (or checkbox) with a title and a line of description. */
export function ChoiceCard(props: {
  name: string;
  value: string;
  checked: boolean;
  onSelect: () => void;
  title: JSX.Element;
  description?: JSX.Element;
  trailing?: JSX.Element;
  children?: JSX.Element;
  type?: 'radio' | 'checkbox';
  decision?: boolean;
  disabled?: boolean;
  class?: string;
  style?: JSX.CSSProperties;
}) {
  return (
    <label
      class={`choice${props.decision ? ' choice--decision' : ''} ${props.class ?? ''}`}
      data-checked={props.checked ? 'true' : 'false'}
      data-disabled={props.disabled ? 'true' : 'false'}
      style={props.style}
    >
      <input
        type={props.type ?? 'radio'}
        name={props.name}
        value={props.value}
        checked={props.checked}
        disabled={props.disabled}
        style={props.decision ? { 'accent-color': 'var(--decision)' } : undefined}
        onChange={() => props.onSelect()}
      />
      <span class="choice__body grow">
        <span class="choice__title">{props.title}</span>
        <Show when={props.description}>
          <span class="choice__desc">{props.description}</span>
        </Show>
        {props.children}
      </span>
      {props.trailing}
    </label>
  );
}

export function Checkbox(
  props: Omit<JSX.InputHTMLAttributes<HTMLInputElement>, 'onChange' | 'type'> & {
    checked: boolean;
    onChange: (checked: boolean) => void;
    label: JSX.Element;
    decision?: boolean;
  },
) {
  const [local, rest] = splitProps(props, ['checked', 'onChange', 'label', 'decision', 'class', 'style']);
  return (
    <label class={`check${local.decision ? ' check--decision' : ''} ${local.class ?? ''}`} style={local.style as JSX.CSSProperties}>
      <input {...rest} type="checkbox" checked={local.checked} onChange={(e) => local.onChange(e.currentTarget.checked)} />
      <span>{local.label}</span>
    </label>
  );
}

export function Radio(
  props: Omit<JSX.InputHTMLAttributes<HTMLInputElement>, 'onChange' | 'type'> & {
    checked: boolean;
    onSelect: () => void;
    label: JSX.Element;
  },
) {
  const [local, rest] = splitProps(props, ['checked', 'onSelect', 'label', 'class']);
  return (
    <label class={`check ${local.class ?? ''}`}>
      <input {...rest} type="radio" checked={local.checked} onChange={() => local.onSelect()} />
      <span>{local.label}</span>
    </label>
  );
}

/** − n + stepper (Settings: concurrent streams 1–8, runners 1–4). */
export function Stepper(props: {
  value: number;
  min: number;
  max: number;
  onChange: (value: number) => void;
  label: string;
  disabled?: boolean;
}) {
  return (
    <span class="stepper" role="group" aria-label={props.label}>
      <button
        type="button"
        aria-label={`Fewer ${props.label.toLowerCase()}`}
        disabled={props.disabled || props.value <= props.min}
        onClick={() => props.onChange(Math.max(props.min, props.value - 1))}
      >
        −
      </button>
      <output aria-live="polite">{props.value}</output>
      <button
        type="button"
        aria-label={`More ${props.label.toLowerCase()}`}
        disabled={props.disabled || props.value >= props.max}
        onClick={() => props.onChange(Math.min(props.max, props.value + 1))}
      >
        +
      </button>
    </span>
  );
}

export function Slider(props: {
  value: number;
  min: number;
  max: number;
  step: number;
  onInput: (value: number) => void;
  label: string;
  valueText?: string;
  id?: string;
}) {
  return (
    <input
      id={props.id}
      type="range"
      class="slider"
      min={props.min}
      max={props.max}
      step={props.step}
      value={props.value}
      aria-label={props.label}
      aria-valuetext={props.valueText}
      onInput={(e) => props.onInput(Number(e.currentTarget.value))}
    />
  );
}
