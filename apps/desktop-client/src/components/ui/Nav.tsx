import { For, Show, type JSX } from 'solid-js';

export interface TabOption<T extends string> {
  value: T;
  label: JSX.Element;
  count?: number | string;
  disabled?: boolean;
}

/**
 * Underline tabs (40 px, 2 px blue line). Arrow keys move between tabs, Home / End jump; the
 * panels are rendered by the caller with `tabPanelProps`.
 */
export function UnderlineTabs<T extends string>(props: {
  options: readonly TabOption<T>[];
  value: T;
  onChange: (value: T) => void;
  label: string;
  /** Prefix for tab and panel ids. */
  idPrefix: string;
  dense?: boolean;
  class?: string;
  trailing?: JSX.Element;
}) {
  let list!: HTMLDivElement;
  const onKeyDown = (e: KeyboardEvent) => {
    const enabled = props.options.filter((o) => !o.disabled);
    const i = enabled.findIndex((o) => o.value === props.value);
    let next = -1;
    if (e.key === 'ArrowRight') next = (i + 1) % enabled.length;
    else if (e.key === 'ArrowLeft') next = (i - 1 + enabled.length) % enabled.length;
    else if (e.key === 'Home') next = 0;
    else if (e.key === 'End') next = enabled.length - 1;
    if (next < 0) return;
    e.preventDefault();
    props.onChange(enabled[next].value);
    queueMicrotask(() => list.querySelector<HTMLButtonElement>('[aria-selected="true"]')?.focus());
  };
  return (
    <div
      ref={list}
      role="tablist"
      aria-label={props.label}
      class={`tabs-line${props.dense ? ' tabs-line--dense' : ''} ${props.class ?? ''}`}
      onKeyDown={onKeyDown}
    >
      <For each={props.options}>
        {(o) => (
          <button
            type="button"
            role="tab"
            id={`${props.idPrefix}-tab-${o.value}`}
            aria-controls={`${props.idPrefix}-panel-${o.value}`}
            aria-selected={o.value === props.value ? 'true' : 'false'}
            tabIndex={o.value === props.value ? 0 : -1}
            disabled={o.disabled}
            onClick={() => props.onChange(o.value)}
          >
            {o.label}
            <Show when={o.count !== undefined}>
              <span class="count">{o.count}</span>
            </Show>
          </button>
        )}
      </For>
      <Show when={props.trailing}>
        <span class="grow" />
        {props.trailing}
      </Show>
    </div>
  );
}

export function tabPanelProps(idPrefix: string, value: string) {
  return {
    role: 'tabpanel' as const,
    id: `${idPrefix}-panel-${value}`,
    'aria-labelledby': `${idPrefix}-tab-${value}`,
    tabIndex: 0,
  };
}

export interface StepOption {
  n: number;
  label: string;
  done?: boolean;
  disabled?: boolean;
}

/** Step tabs with 20 px numbered circles (Hire wizard). */
export function StepTabs(props: { steps: readonly StepOption[]; current: number; onChange: (n: number) => void; label: string }) {
  return (
    <nav aria-label={props.label} class="tabs-step">
      <For each={props.steps}>
        {(s) => (
          <button
            type="button"
            aria-current={s.n === props.current ? 'step' : undefined}
            data-done={s.done ? 'true' : 'false'}
            disabled={s.disabled}
            onClick={() => props.onChange(s.n)}
          >
            <span class="n" aria-hidden="true">
              {s.done && s.n !== props.current ? '✓' : s.n}
            </span>
            {s.label}
            <span class="visually-hidden">{s.done ? ', done' : ''}</span>
          </button>
        )}
      </For>
    </nav>
  );
}
