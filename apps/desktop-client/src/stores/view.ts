// View state that outlives a page visit (plan P2.3): the floor's selected agent, side-panel tab,
// zoom and filters. Kept in memory only; a restart starts from the defaults.

import { createRoot, createSignal } from 'solid-js';

export type SideTab = 'inspector' | 'team' | 'activity';
export type TeamFilter = 'all' | 'idle' | 'needs';

const view = createRoot(() => {
  const [selectedAgent, setSelectedAgent] = createSignal<string | null>(null);
  const [sideTab, setSideTab] = createSignal<SideTab>('inspector');
  const [teamFilter, setTeamFilter] = createSignal<TeamFilter>('all');
  const [zoom, setZoom] = createSignal(1);
  const [liveTab, setLiveTab] = createSignal<'code' | 'think'>('code');
  return { selectedAgent, setSelectedAgent, sideTab, setSideTab, teamFilter, setTeamFilter, zoom, setZoom, liveTab, setLiveTab };
});

export const selectedAgent = view.selectedAgent;
export const sideTab = view.sideTab;
export const setSideTab = view.setSideTab;
export const teamFilter = view.teamFilter;
export const setTeamFilter = view.setTeamFilter;
export const zoom = view.zoom;

/** Floor zoom steps; below 75 % name tags become tokens, below 50 % dots (DS-Floor-Kit). */
export const ZOOM_STEPS = [0.5, 0.75, 1, 1.25, 1.5] as const;

export function setZoom(z: number): void {
  view.setZoom(Math.min(ZOOM_STEPS[ZOOM_STEPS.length - 1], Math.max(ZOOM_STEPS[0], z)));
}

export function zoomBy(dir: 1 | -1): void {
  const i = ZOOM_STEPS.findIndex((s) => s >= zoom() - 1e-6);
  const next = ZOOM_STEPS[Math.min(ZOOM_STEPS.length - 1, Math.max(0, (i < 0 ? 2 : i) + dir))];
  setZoom(next);
}

/** Selects an agent in the side-panel inspector. */
export function selectAgent(id: string | null): void {
  view.setSelectedAgent(id);
  if (id) view.setSideTab('inspector');
}
