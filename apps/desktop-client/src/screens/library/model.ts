// Library figures (plan P2.19, Library artboard) as pure functions: groups, names and meta
// lines, status tones, and the rules for adding a document.

import { dayClock } from '../../lib/format';
import type { Agent, DocStatusKind, WikiDoc, WikiGroup } from '../../protocol';

export const GROUPS: readonly { key: WikiGroup; label: string }[] = [
  { key: 'PINNED', label: 'Pinned for every agent' },
  { key: 'DESIGN', label: 'Design' },
  { key: 'DECISIONS', label: 'Decisions' },
  { key: 'OTHER', label: 'Other documents' },
];

export interface DocGroup {
  key: WikiGroup;
  label: string;
  docs: WikiDoc[];
}

/** `docs/API_CONTRACTS.md` → `API_CONTRACTS.md`. */
export function docName(path: string): string {
  const parts = path.split(/[\\/]/);
  return parts[parts.length - 1] || path;
}

/** Where a document is listed: an unpinned doc never sits under "Pinned for every agent". */
export function shelfOf(d: Pick<WikiDoc, 'group' | 'pinned'>): WikiGroup {
  if (d.group === 'PINNED' && !d.pinned) return 'OTHER';
  return d.group;
}

/** The shelves with their documents, filtered by a search over name, title and path. */
export function libraryGroups(docs: readonly WikiDoc[], filter = ''): DocGroup[] {
  const q = filter.trim().toLowerCase();
  const match = (d: WikiDoc) => !q || d.title.toLowerCase().includes(q) || d.path.toLowerCase().includes(q);
  return GROUPS.map((g) => ({
    ...g,
    docs: docs
      .filter((d) => shelfOf(d) === g.key && match(d))
      .sort((a, b) => docName(a.path).localeCompare(docName(b.path)) || a.path.localeCompare(b.path)),
  })).filter((g) => g.docs.length);
}

export function firstDoc(groups: readonly DocGroup[]): WikiDoc | null {
  return groups[0]?.docs[0] ?? null;
}

/** Who wrote it: an agent's name, "You" for documents you added. */
export function ownerName(ownerId: string | null, agents: Readonly<Record<string, Pick<Agent, 'name'>>>): string {
  if (!ownerId) return 'The office';
  if (ownerId === 'user') return 'You';
  return agents[ownerId]?.name ?? 'A former employee';
}

/** "v2 · Nora · 13:56". */
export function docMeta(d: Pick<WikiDoc, 'current_rev' | 'owner_agent_id' | 'updated_at'>, agents: Readonly<Record<string, Pick<Agent, 'name'>>>, now: number): string {
  return `${d.current_rev} · ${ownerName(d.owner_agent_id, agents)} · ${dayClock(d.updated_at, now)}`;
}

export function isDraft(d: Pick<WikiDoc, 'status_kind'>): boolean {
  return d.status_kind === 'DRAFT';
}

export function statusTone(kind: DocStatusKind): 'done' | 'decision' | 'waiting' | 'neutral' {
  switch (kind) {
    case 'APPROVED':
      return 'done';
    case 'GATE_APPROVED':
      return 'decision';
    case 'DRAFT':
      return 'waiting';
    default:
      return 'neutral';
  }
}

// ---- Adding a document ------------------------------------------------------------------------

/** `Release notes` → `docs/RELEASE_NOTES.md`, like the team's own docs. */
export function defaultPath(title: string): string {
  const slug = title
    .trim()
    .replace(/[^A-Za-z0-9]+/g, '_')
    .replace(/^_+|_+$/g, '')
    .toUpperCase();
  return `docs/${slug || 'NOTES'}.md`;
}

/** Why a workspace path will not do, or null. Mirrors the daemon's normalisation. */
export function pathError(path: string): string | null {
  const p = path.trim().replace(/\\/g, '/');
  if (!p) return 'Give the document a path in the workspace.';
  if (p.startsWith('/') || /^[A-Za-z]:/.test(p)) return 'Use a path inside the workspace, like docs/NOTES.md.';
  if (p.split('/').some((s) => s === '..')) return 'The path cannot leave the workspace.';
  if (p.endsWith('/')) return 'End the path with a file name.';
  if (!/\.[A-Za-z0-9]{1,8}$/.test(p)) return 'End the file name with an extension, like .md.';
  if (/(^|\/)\.git(\/|$)/.test(p) || /(^|\/)\.env(\.|$)/.test(p)) return 'That path is protected.';
  return null;
}
