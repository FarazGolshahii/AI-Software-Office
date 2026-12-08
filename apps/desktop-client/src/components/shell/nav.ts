// Routes and URL-driven overlays (plan §1.1): drawers live in `?panel=`, dialogs in `?dialog=`,
// so the back button closes them and every overlay has a link.

import { useLocation, useNavigate, useSearchParams } from '@solidjs/router';

export type PanelKind = 'inspect' | 'tap' | 'alerts';
export type DialogKind = 'briefing' | 'hire' | 'cap' | 'limits' | 'pricing' | 'prompt';

/** Query keys owned by overlays; cleared when an overlay closes. */
const PANEL_KEYS = ['panel', 'agent', 'mode', 'alert', 'tab', 'approval'] as const;
const DIALOG_KEYS = ['dialog', 'step', 'slot', 'role', 'clone', 'edit'] as const;

export const ROUTES = {
  onboarding: '/onboarding',
  desk: '/desk',
  office: '/office',
  board: '/board',
  library: '/library',
  costs: '/costs',
  team: '/team',
  workflow: '/team/workflow',
  settings: '/settings',
  gate: (taskId: string) => `/gate/${encodeURIComponent(taskId)}`,
  delivered: (projectId: string) => `/projects/${encodeURIComponent(projectId)}/delivered`,
  doc: (docId: string) => `/library/${encodeURIComponent(docId)}`,
} as const;

/** `#/path?query` for plain anchors (HashRouter). */
export function hashHref(path: string, query?: Record<string, string | number | null | undefined>): string {
  const q = new URLSearchParams();
  for (const [k, v] of Object.entries(query ?? {})) if (v !== null && v !== undefined && v !== '') q.set(k, String(v));
  const s = q.toString();
  return `#${path}${s ? `?${s}` : ''}`;
}

type Params = Record<string, string | undefined>;

export function useOverlays() {
  const [params, setParams] = useSearchParams<Params>();
  const navigate = useNavigate();
  const location = useLocation();
  const clear = (keys: readonly string[]): Params => Object.fromEntries(keys.map((k) => [k, undefined]));
  return {
    params,
    panel: () => params.panel as PanelKind | undefined,
    agent: () => params.agent,
    dialog: () => params.dialog as DialogKind | undefined,
    step: () => Math.min(5, Math.max(1, Number(params.step ?? 1) || 1)),
    openPanel(panel: PanelKind, extra: Params = {}) {
      setParams({ ...clear(PANEL_KEYS), panel, ...extra });
    },
    inspect(agentId: string) {
      setParams({ ...clear(PANEL_KEYS), panel: 'inspect', agent: agentId });
    },
    tap(agentId: string, extra: Params = {}) {
      setParams({ ...clear(PANEL_KEYS), panel: 'tap', agent: agentId, ...extra });
    },
    closePanel() {
      setParams(clear(PANEL_KEYS), { replace: true });
    },
    openDialog(dialog: DialogKind, extra: Params = {}) {
      setParams({ ...clear(DIALOG_KEYS), dialog, ...extra });
    },
    setStep(step: number) {
      setParams({ step: String(step) }, { replace: true });
    },
    closeDialog() {
      setParams(clear(DIALOG_KEYS), { replace: true });
    },
    /** Go to a page, keeping no overlay. */
    go(path: string, query?: Params) {
      const q = new URLSearchParams();
      for (const [k, v] of Object.entries(query ?? {})) if (v) q.set(k, v);
      const s = q.toString();
      navigate(`${path}${s ? `?${s}` : ''}`);
    },
    path: () => location.pathname,
  };
}
