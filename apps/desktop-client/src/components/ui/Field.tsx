import { children as resolveChildren, createUniqueId, splitProps, Show, untrack, type JSX } from 'solid-js';
import { Icon } from '../../design/Icon';

export interface FieldProps {
  label: JSX.Element;
  /** Id of the control; generated when absent and passed to the child render function. */
  id?: string;
  hint?: JSX.Element;
  error?: string | null | false;
  muted?: boolean;
  class?: string;
  style?: JSX.CSSProperties;
  /**
   * Renders the control, once. Read `id`, `describedBy` and `invalid` where the control uses
   * them (`invalid={f.invalid}`), not into locals: they follow the error and hint as they change.
   */
  children: (ids: FieldIds) => JSX.Element;
}

export interface FieldIds {
  readonly id: string;
  readonly describedBy: string | undefined;
  readonly invalid: boolean;
}

/** Label, control, then a hint or an error line (DS-Components "Text fields"). */
export function Field(props: FieldProps) {
  const auto = createUniqueId();
  const id = () => props.id ?? `f-${auto}`;
  const hintId = () => `${id()}-hint`;
  const errId = () => `${id()}-err`;
  const hint = resolveChildren(() => props.hint);
  const describedBy = () => (props.error ? errId() : hint() ? hintId() : undefined);
  // The control is built once and its ids follow along as getters: rebuilding it whenever an
  // error came or went would drop the caret out of the field the person is typing in.
  const control = untrack(() =>
    props.children({
      get id() {
        return id();
      },
      get describedBy() {
        return describedBy();
      },
      get invalid() {
        return !!props.error;
      },
    }),
  );
  return (
    <div class={`field ${props.class ?? ''}`} style={props.style}>
      <label for={id()} class={`field__label${props.muted ? ' field__label--muted' : ''}`}>
        {props.label}
      </label>
      {control}
      <Show
        when={props.error}
        fallback={
          <Show when={hint()}>
            <span id={hintId()} class="field__hint">
              {hint()}
            </span>
          </Show>
        }
      >
        <span id={errId()} class="field__error" role="alert">
          <Icon name="info" size={16} />
          {props.error}
        </span>
      </Show>
    </div>
  );
}

export function TextInput(props: JSX.InputHTMLAttributes<HTMLInputElement> & { mono?: boolean; invalid?: boolean }) {
  const [local, rest] = splitProps(props, ['mono', 'invalid', 'class']);
  return (
    <input
      type="text"
      {...rest}
      class={`input${local.mono ? ' input--mono' : ''} ${local.class ?? ''}`}
      aria-invalid={local.invalid ? 'true' : undefined}
    />
  );
}

export function TextArea(props: JSX.TextareaHTMLAttributes<HTMLTextAreaElement> & { mono?: boolean; invalid?: boolean }) {
  const [local, rest] = splitProps(props, ['mono', 'invalid', 'class']);
  return (
    <textarea
      {...rest}
      class={`textarea${local.mono ? ' textarea--mono' : ''} ${local.class ?? ''}`}
      aria-invalid={local.invalid ? 'true' : undefined}
    />
  );
}

export interface SelectOption {
  value: string;
  label: string;
  disabled?: boolean;
}

export function Select(
  props: Omit<JSX.SelectHTMLAttributes<HTMLSelectElement>, 'onChange'> & {
    options: readonly SelectOption[];
    value: string;
    onChange: (value: string) => void;
    invalid?: boolean;
  },
) {
  const [local, rest] = splitProps(props, ['options', 'value', 'onChange', 'invalid', 'class']);
  return (
    <select
      {...rest}
      class={`select ${local.class ?? ''}`}
      value={local.value}
      aria-invalid={local.invalid ? 'true' : undefined}
      onChange={(e) => local.onChange(e.currentTarget.value)}
    >
      {local.options.map((o) => (
        <option value={o.value} disabled={o.disabled} selected={o.value === local.value}>
          {o.label}
        </option>
      ))}
    </select>
  );
}

/** A money input with a leading "$" (Budget cap, presets' custom amount). */
export function MoneyInput(props: {
  id?: string;
  value: string;
  onInput: (value: string) => void;
  invalid?: boolean;
  describedBy?: string;
  placeholder?: string;
  suffix?: string;
  disabled?: boolean;
  label?: string;
  onBlur?: () => void;
  onKeyDown?: (e: KeyboardEvent) => void;
}) {
  return (
    <span class="input-affix" data-invalid={props.invalid ? 'true' : 'false'}>
      <span aria-hidden="true">$</span>
      <input
        id={props.id}
        type="text"
        inputmode="decimal"
        value={props.value}
        placeholder={props.placeholder ?? '0.00'}
        aria-invalid={props.invalid ? 'true' : undefined}
        aria-describedby={props.describedBy}
        aria-label={props.label}
        disabled={props.disabled}
        onInput={(e) => props.onInput(e.currentTarget.value)}
        onBlur={() => props.onBlur?.()}
        onKeyDown={(e) => props.onKeyDown?.(e)}
      />
      {props.suffix && <span class="suffix">{props.suffix}</span>}
    </span>
  );
}

export function SearchInput(props: {
  value: string;
  onInput: (value: string) => void;
  placeholder?: string;
  label: string;
  size?: 'sm' | 'md';
  class?: string;
  style?: JSX.CSSProperties;
  ref?: (el: HTMLInputElement) => void;
}) {
  return (
    <span class={`search${props.size === 'sm' ? ' search--sm' : ''} ${props.class ?? ''}`} style={props.style}>
      <Icon name="search" size={16} />
      <input
        ref={props.ref}
        type="search"
        class="input"
        value={props.value}
        placeholder={props.placeholder}
        aria-label={props.label}
        onInput={(e) => props.onInput(e.currentTarget.value)}
      />
    </span>
  );
}

/** Parses a money string like "12", "12.5", "$1,200.00". NaN when invalid. */
export function parseMoney(text: string): number {
  const cleaned = text.replace(/[$,\s]/g, '');
  if (!/^\d+(\.\d{0,2})?$/.test(cleaned)) return NaN;
  return Number(cleaned);
}
