// What the Hire wizard's steps share: the draft blueprint and the facts around it.

import type { SetStoreFunction } from 'solid-js/store';
import type { Agent, AgentBlueprint, AgentRevision, DeskSlot } from '../../protocol';
import type { SettingsBundle, Templates } from '../../stores/catalog';
import type { StepErrors } from './draft';

export interface HireCtx {
  draft: AgentBlueprint;
  setDraft: SetStoreFunction<AgentBlueprint>;
  mode: 'new' | 'edit';
  /** The agent being edited (edit mode). */
  agent: () => Agent | null;
  /** The saved blueprint an edit started from. */
  original: () => AgentBlueprint | null;
  revisions: () => AgentRevision[];
  /** Template chip pressed in step 1 (`null` = Blank). */
  templateKey: () => string | null;
  /** What the draft started from, for the desk preview ("Security Auditor", "Clone of Ravi"). */
  origin: () => string;
  applyTemplate: (key: string | null) => void;
  seat: () => string | null;
  setSeat: (id: string | null) => void;
  slots: () => DeskSlot[];
  /** Errors to show on the current step (after a Next or Hire attempt). */
  errors: () => StepErrors;
  /** An error the daemon returned for a field (`name`, `route`, …). */
  serverError: () => { field: string; message: string } | null;
  /** Colleagues on the floor (not dismissed; the edited agent excluded). */
  team: () => Agent[];
  /** Colleagues' current blueprints by agent id (loaded in the background). */
  blueprints: () => Record<string, AgentBlueprint>;
  takenNames: () => string[];
  settings: () => SettingsBundle | null;
  templates: () => Templates | null;
  /** Accepted insertion rewires, keyed `agentId:routeIndex`. */
  insertions: () => ReadonlySet<string>;
  setInsertion: (key: string, on: boolean) => void;
  goStep: (n: number) => void;
  close: () => void;
  /** "v1 · draft", or "v5 · draft" when editing v4. */
  versionLabel: () => string;
  /** Display name for copy ("Sara", or "this employee" while empty). */
  who: () => string;
}

export const insertionKey = (agentId: string, routeIndex: number) => `${agentId}:${routeIndex}`;
