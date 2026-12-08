// Dialogs, drawers and popovers (plan P2.3, DS-Layout): dialogs of 680 / 720 / 1080 px over a
// 42 % scrim, drawers of 460 / 560 px over a 16 % scrim. Each one traps focus, closes on Esc
// (only the top-most one) and returns focus to whatever opened it.

import { createSignal, createUniqueId, onCleanup, onMount, Show, type JSX } from 'solid-js';
import { Portal } from 'solid-js/web';
import { IconButton } from './Button';

const FOCUSABLE =
  'a[href], button:not([disabled]), input:not([disabled]):not([type="hidden"]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"]), [contenteditable="true"]';

/** Overlays open right now, bottom first; Esc and focus trapping act on the last one. */
const stack: HTMLElement[] = [];

function topmost(el: HTMLElement): boolean {
  return stack[stack.length - 1] === el;
}

function focusables(root: HTMLElement): HTMLElement[] {
  return [...root.querySelectorAll<HTMLElement>(FOCUSABLE)].filter((el) => el.offsetParent !== null || el === document.activeElement);
}

/**
 * Registers `el` as the top overlay: moves focus in (to `[data-autofocus]`, else the first
 * control, else the container), keeps Tab inside, calls `onEscape` on Esc and gives focus back
 * when it goes away.
 */
export function useOverlay(el: () => HTMLElement | undefined, onEscape: () => void): void {
  let returnTo: HTMLElement | null = null;
  const onKey = (e: KeyboardEvent) => {
    const root = el();
    if (!root || !topmost(root)) return;
    if (e.key === 'Escape') {
      // Let an open native control (select, IME) take its own Esc first.
      if (e.defaultPrevented) return;
      e.preventDefault();
      e.stopPropagation();
      onEscape();
      return;
    }
    if (e.key !== 'Tab') return;
    const items = focusables(root);
    if (!items.length) {
      e.preventDefault();
      root.focus();
      return;
    }
    const first = items[0];
    const last = items[items.length - 1];
    const active = document.activeElement as HTMLElement | null;
    if (e.shiftKey && (active === first || !root.contains(active))) {
      e.preventDefault();
      last.focus();
    } else if (!e.shiftKey && (active === last || !root.contains(active))) {
      e.preventDefault();
      first.focus();
    }
  };
  onMount(() => {
    const root = el();
    if (!root) return;
    returnTo = document.activeElement as HTMLElement | null;
    stack.push(root);
    document.addEventListener('keydown', onKey, true);
    queueMicrotask(() => {
      if (root.contains(document.activeElement)) return;
      const target = root.querySelector<HTMLElement>('[data-autofocus]') ?? focusables(root)[0] ?? root;
      target.focus({ preventScroll: true });
    });
  });
  onCleanup(() => {
    const root = el();
    const i = root ? stack.indexOf(root) : -1;
    if (i >= 0) stack.splice(i, 1);
    document.removeEventListener('keydown', onKey, true);
    if (returnTo && document.contains(returnTo)) returnTo.focus({ preventScroll: true });
  });
}

/** True while any dialog or drawer is open (global shortcuts stay quiet). */
export function overlayOpen(): boolean {
  return stack.length > 0;
}

export type DialogSize = 'small' | 'confirm' | 'briefing' | 'editor';

export interface DialogProps {
  title: JSX.Element;
  subtitle?: JSX.Element;
  size?: DialogSize;
  onClose: () => void;
  /** Header content after the title (status pills, timers). */
  headExtra?: JSX.Element;
  children: JSX.Element;
  footer?: JSX.Element;
  /** Replaces the default head (the Hire wizard's own header). */
  head?: JSX.Element;
  /** Clicking the scrim closes (off for editors with unsaved input). */
  dismissOnScrim?: boolean;
  bodyClass?: string;
  bodyStyle?: JSX.CSSProperties;
  role?: 'dialog' | 'alertdialog';
  label?: string;
}

/** Title says what happens, body the consequence, the confirm button repeats the verb. */
export function Dialog(props: DialogProps) {
  let box!: HTMLDivElement;
  const titleId = `dlg-${createUniqueId()}`;
  useOverlay(() => box, () => props.onClose());
  return (
    <Portal>
      <div
        class="scrim scrim--dialog"
        onMouseDown={(e) => {
          if (e.target === e.currentTarget && props.dismissOnScrim !== false) props.onClose();
        }}
      >
        <div
          ref={box}
          class={`dialog dialog--${props.size ?? 'confirm'}`}
          role={props.role ?? 'dialog'}
          aria-modal="true"
          aria-labelledby={props.label ? undefined : titleId}
          aria-label={props.label}
          tabIndex={-1}
        >
          <Show
            when={props.head}
            fallback={
              <div class="dialog__head">
                <div class="grow">
                  <h2 id={titleId} class="dialog__title">
                    {props.title}
                  </h2>
                  <Show when={props.subtitle}>
                    <p class="dialog__sub">{props.subtitle}</p>
                  </Show>
                </div>
                {props.headExtra}
                <IconButton icon="close" label="Close" onClick={() => props.onClose()} iconSize={20} />
              </div>
            }
          >
            <span id={titleId} class="visually-hidden">
              {props.title}
            </span>
            {props.head}
          </Show>
          <div class={`dialog__body ${props.bodyClass ?? ''}`} style={props.bodyStyle}>
            {props.children}
          </div>
          <Show when={props.footer}>
            <div class="dialog__foot">{props.footer}</div>
          </Show>
        </div>
      </div>
    </Portal>
  );
}

export interface DrawerProps {
  label: string;
  width?: 'narrow' | 'wide';
  onClose: () => void;
  head: JSX.Element;
  children: JSX.Element;
  footer?: JSX.Element;
  bodyStyle?: JSX.CSSProperties;
  bodyClass?: string;
}

/** Right-hand drawer over a 16 % scrim (inspector 560 px, tap and alerts 460 px). */
export function Drawer(props: DrawerProps) {
  let panel!: HTMLElement;
  useOverlay(() => panel, () => props.onClose());
  return (
    <Portal>
      <div class="scrim scrim--drawer" onMouseDown={() => props.onClose()} />
      <aside
        ref={panel}
        class={`drawer${props.width === 'narrow' ? ' drawer--narrow' : ''}`}
        role="dialog"
        aria-modal="true"
        aria-label={props.label}
        tabIndex={-1}
      >
        <div class="drawer__head">{props.head}</div>
        <div class={`drawer__body ${props.bodyClass ?? ''}`} style={props.bodyStyle}>
          {props.children}
        </div>
        <Show when={props.footer}>
          <div class="drawer__foot">{props.footer}</div>
        </Show>
      </aside>
    </Portal>
  );
}

/** A small confirmation dialog; focus starts on the safe choice. */
export function ConfirmDialog(props: {
  title: string;
  body: JSX.Element;
  confirmLabel: string;
  cancelLabel?: string;
  tone?: 'danger' | 'decision' | 'primary';
  busy?: boolean;
  onConfirm: () => void;
  onCancel: () => void;
}) {
  return (
    <Dialog
      title={props.title}
      size="small"
      role="alertdialog"
      onClose={props.onCancel}
      footer={
        <>
          <button type="button" class="btn btn--secondary" data-autofocus onClick={() => props.onCancel()}>
            {props.cancelLabel ?? 'Cancel'}
          </button>
          <button
            type="button"
            class={`btn btn--${props.tone ?? 'danger'}`}
            aria-busy={props.busy ? 'true' : undefined}
            disabled={props.busy}
            onClick={() => props.onConfirm()}
          >
            {props.confirmLabel}
          </button>
        </>
      }
    >
      <p style={{ margin: 0, 'font-size': '13px', 'line-height': '19px', color: 'var(--ink-secondary)' }}>{props.body}</p>
    </Dialog>
  );
}

/**
 * A popover anchored to a trigger (Reassign, project switcher). Closes on Esc, outside click and
 * blur of the whole menu; arrow keys move between `.menu-item`s.
 */
export function Popover(props: {
  anchor: HTMLElement;
  onClose: () => void;
  label: string;
  children: JSX.Element;
  placement?: 'bottom-start' | 'bottom-end' | 'top-start' | 'top-end';
  width?: number;
}) {
  let box!: HTMLDivElement;
  const [pos, setPos] = createSignal<{ top: number; left: number }>({ top: 0, left: 0 });
  const place = () => {
    const r = props.anchor.getBoundingClientRect();
    const w = box?.offsetWidth || props.width || 240;
    const h = box?.offsetHeight || 200;
    const p = props.placement ?? 'bottom-start';
    let top = p.startsWith('bottom') ? r.bottom + 6 : r.top - h - 6;
    let left = p.endsWith('start') ? r.left : r.right - w;
    if (top + h > window.innerHeight - 8) top = Math.max(8, r.top - h - 6);
    if (top < 8) top = r.bottom + 6;
    left = Math.max(8, Math.min(left, window.innerWidth - w - 8));
    setPos({ top, left });
  };
  useOverlay(() => box, () => props.onClose());
  onMount(() => {
    place();
    requestAnimationFrame(place);
    const outside = (e: MouseEvent) => {
      if (!box.contains(e.target as Node) && !props.anchor.contains(e.target as Node)) props.onClose();
    };
    const onResize = () => place();
    document.addEventListener('mousedown', outside, true);
    window.addEventListener('resize', onResize);
    window.addEventListener('scroll', onResize, true);
    onCleanup(() => {
      document.removeEventListener('mousedown', outside, true);
      window.removeEventListener('resize', onResize);
      window.removeEventListener('scroll', onResize, true);
    });
  });
  const onKeyDown = (e: KeyboardEvent) => {
    if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp') return;
    const items = [...box.querySelectorAll<HTMLElement>('.menu-item:not(:disabled)')];
    if (!items.length) return;
    e.preventDefault();
    const i = items.indexOf(document.activeElement as HTMLElement);
    const next = e.key === 'ArrowDown' ? (i + 1) % items.length : (i - 1 + items.length) % items.length;
    items[next].focus();
  };
  return (
    <Portal>
      <div
        ref={box}
        class="popover"
        role="dialog"
        aria-label={props.label}
        tabIndex={-1}
        style={{ top: `${pos().top}px`, left: `${pos().left}px`, width: props.width ? `${props.width}px` : undefined }}
        onKeyDown={onKeyDown}
      >
        {props.children}
      </div>
    </Portal>
  );
}
