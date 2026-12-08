// Page-only UI state (plan P2.3): theme, toasts and motion preference.

import { createRoot, createSignal } from 'solid-js';
import { createStore, produce } from 'solid-js/store';

export type ThemeChoice = 'system' | 'day' | 'night';
export type Theme = 'day' | 'night';

const THEME_KEY = 'office.theme';

function readThemeChoice(): ThemeChoice {
  try {
    const v = localStorage.getItem(THEME_KEY);
    if (v === 'day' || v === 'night' || v === 'system') return v;
  } catch {
    /* storage blocked */
  }
  return 'system';
}

export interface ToastItem {
  id: number;
  text: string;
  tone: 'default' | 'success' | 'error';
  action?: { label: string; run: () => void };
  /** ms; 0 keeps it until dismissed. */
  duration: number;
}

export interface ToastInput {
  text: string;
  tone?: ToastItem['tone'];
  action?: ToastItem['action'];
  /** Shorthand for an "Undo" action. */
  undo?: () => void;
  duration?: number;
}

const ui = createRoot(() => {
  const [themeChoice, setThemeChoiceSignal] = createSignal<ThemeChoice>(readThemeChoice());
  const media = typeof window !== 'undefined' && window.matchMedia ? window.matchMedia('(prefers-color-scheme: dark)') : null;
  const [systemDark, setSystemDark] = createSignal(media?.matches ?? false);
  media?.addEventListener('change', (e) => setSystemDark(e.matches));
  const motionMedia =
    typeof window !== 'undefined' && window.matchMedia ? window.matchMedia('(prefers-reduced-motion: reduce)') : null;
  const [reducedMotion, setReducedMotion] = createSignal(motionMedia?.matches ?? false);
  motionMedia?.addEventListener('change', (e) => setReducedMotion(e.matches));
  const [toasts, setToasts] = createStore<ToastItem[]>([]);
  return { themeChoice, setThemeChoiceSignal, systemDark, reducedMotion, toasts, setToasts };
});

export const themeChoice = ui.themeChoice;
export const reducedMotion = ui.reducedMotion;
export const toasts = ui.toasts;

/** The palette in use: the choice, or the system's when the choice is `system`. */
export function theme(): Theme {
  const c = ui.themeChoice();
  if (c === 'system') return ui.systemDark() ? 'night' : 'day';
  return c;
}

export function applyTheme(t: Theme = theme()): void {
  if (typeof document === 'undefined') return;
  document.documentElement.dataset.theme = t;
  const meta = document.querySelector('meta[name="theme-color"]');
  meta?.setAttribute('content', t === 'night' ? '#0F1115' : '#F4F3EF');
}

/** Sets the theme choice; the caller also saves it to the daemon's app settings. */
export function setThemeChoice(c: ThemeChoice): void {
  ui.setThemeChoiceSignal(c);
  try {
    localStorage.setItem(THEME_KEY, c);
  } catch {
    /* storage blocked */
  }
}

let nextToast = 1;
const timers = new Map<number, ReturnType<typeof setTimeout>>();

export function dismissToast(id: number): void {
  const t = timers.get(id);
  if (t) clearTimeout(t);
  timers.delete(id);
  ui.setToasts((list) => list.filter((x) => x.id !== id));
}

/** Shows a dark toast (DS-Components); returns its id. At most three at a time. */
export function toast(input: ToastInput | string): number {
  const t: ToastInput = typeof input === 'string' ? { text: input } : input;
  const id = nextToast++;
  const action = t.action ?? (t.undo ? { label: 'Undo', run: t.undo } : undefined);
  const duration = t.duration ?? (action ? 8000 : t.tone === 'error' ? 7000 : 4500);
  ui.setToasts(
    produce((list) => {
      list.push({ id, text: t.text, tone: t.tone ?? 'default', action, duration });
      while (list.length > 3) {
        const old = list.shift();
        if (old) timers.delete(old.id);
      }
    }),
  );
  if (duration > 0) timers.set(id, setTimeout(() => dismissToast(id), duration));
  return id;
}

/** Pauses auto-dismiss while the pointer or focus is on a toast. */
export function holdToast(id: number): void {
  const t = timers.get(id);
  if (t) clearTimeout(t);
  timers.delete(id);
}

export function releaseToast(id: number, ms = 3000): void {
  if (timers.has(id)) return;
  if (!ui.toasts.some((x) => x.id === id)) return;
  timers.set(id, setTimeout(() => dismissToast(id), ms));
}

/** A toast for a failed command, with the daemon's message. */
export function toastError(e: unknown, prefix?: string): void {
  const message = e instanceof Error ? e.message : String(e);
  toast({ text: prefix ? `${prefix}: ${message}` : message, tone: 'error' });
}
