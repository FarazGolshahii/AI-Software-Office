// Cached daemon queries that several screens share: role templates and starter teams, the
// settings bundle and each agent's current blueprint.

import { createSignal } from 'solid-js';
import type { AgentBlueprint, AppSettings, CommandPolicyRule, ModelPrice, RoleTemplate, StandingPermission, TeamTemplate } from '../protocol';
import { office, query } from './office';

export interface Templates {
  roles: RoleTemplate[];
  teams: TeamTemplate[];
}

const [templates, setTemplates] = createSignal<Templates | null>(null);
let templatesLoading: Promise<Templates> | null = null;

/** Role templates and starter teams (`GetTemplates`), fetched once. */
export function loadTemplates(): Promise<Templates> {
  const have = templates();
  if (have) return Promise.resolve(have);
  if (!templatesLoading) {
    templatesLoading = query({ type: 'GetTemplates' }, 'Templates')
      .then((r) => {
        const t = { roles: r.roles, teams: r.teams };
        setTemplates(t);
        return t;
      })
      .catch((e) => {
        templatesLoading = null;
        throw e;
      });
  }
  return templatesLoading;
}

/** Reactive templates; starts the fetch on first read. */
export function useTemplates(): () => Templates | null {
  void loadTemplates().catch(() => undefined);
  return templates;
}

export interface SettingsBundle {
  settings: AppSettings;
  pricing: ModelPrice[];
  policy: CommandPolicyRule[];
  standing: StandingPermission[];
}

const [settings, setSettings] = createSignal<SettingsBundle | null>(null);
const [settingsError, setSettingsError] = createSignal<string | null>(null);
let settingsLoading: Promise<SettingsBundle> | null = null;

/** The cached bundle, without starting a fetch. */
export const cachedSettings = settings;

/** App settings, pricing, command policy and the project's standing permissions (`GetSettings`). */
export function loadSettings(force = false): Promise<SettingsBundle> {
  if (!force && settings()) return Promise.resolve(settings()!);
  if (!force && settingsLoading) return settingsLoading;
  settingsLoading = query({ type: 'GetSettings', project_id: office.project?.id ?? null }, 'Settings')
    .then((r) => {
      const s = { settings: r.settings, pricing: r.pricing, policy: r.policy, standing: r.standing };
      setSettings(s);
      setSettingsError(null);
      return s;
    })
    .catch((e) => {
      setSettingsError(e instanceof Error ? e.message : String(e));
      throw e;
    })
    .finally(() => {
      settingsLoading = null;
    });
  return settingsLoading;
}

export function useSettings(): { data: () => SettingsBundle | null; error: () => string | null; reload: () => Promise<SettingsBundle> } {
  if (!settings()) void loadSettings().catch(() => undefined);
  return { data: settings, error: settingsError, reload: () => loadSettings(true) };
}

/** Patches the cached bundle after a successful command (no refetch needed). */
export function patchSettings(fn: (s: SettingsBundle) => SettingsBundle): void {
  const s = settings();
  if (s) setSettings(fn(s));
}

const blueprints = new Map<string, { rev: number; blueprint: AgentBlueprint }>();

/** An agent's current blueprint (newest revision), cached until its revision changes. */
export async function latestBlueprint(agentId: string): Promise<{ rev: number; blueprint: AgentBlueprint }> {
  const want = office.agents[agentId]?.current_rev;
  const hit = blueprints.get(agentId);
  if (hit && (want === undefined || hit.rev === want)) return hit;
  const r = await query({ type: 'GetRevisions', agent_id: agentId }, 'Revisions');
  const newest = [...r.revisions].sort((a, b) => b.rev - a.rev)[0];
  if (!newest) throw new Error('This agent has no saved blueprint.');
  const entry = { rev: newest.rev, blueprint: newest.blueprint };
  blueprints.set(agentId, entry);
  return entry;
}
