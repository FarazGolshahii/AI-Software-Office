// Settings figures and rules (plan P2.18, Settings artboard), as pure functions so the page and
// the tests agree: provider rows and pills, the command-policy cards, and the value lines.

import { ago, dayClock, plural } from '../../lib/format';
import type { CommandPolicyRule, DaemonInfo, ModelPrice, PolicyTier, Provider, ProviderKind, ProviderStatus, StandingPermission } from '../../protocol';

export const SECTIONS = [
  { id: 'models', title: 'Model providers', desc: 'Keys live in your system keychain. The office stores only a reference name.' },
  { id: 'limits', title: 'Concurrency', desc: 'Extra work waits in line instead of slowing down your computer.' },
  { id: 'sandbox', title: 'Sandbox', desc: 'Where agents’ build and test commands run.' },
  { id: 'policy', title: 'Command policy', desc: 'Checked before any process starts.' },
  { id: 'git', title: 'Git safety', desc: 'Agents never touch your main branch or push anywhere.' },
  { id: 'recovery', title: 'Loops and recovery', desc: 'What happens when something goes wrong.' },
  { id: 'data', title: 'Data and privacy', desc: 'Nothing about your projects leaves this computer except calls to the providers you connected.' },
  { id: 'daemon', title: 'Background office', desc: 'The office keeps working when this window is closed.' },
] as const;

export type SectionId = (typeof SECTIONS)[number]['id'];

/** `#policy` → `policy` when it names a section. */
export function sectionFromHash(hash: string): SectionId | null {
  const id = hash.replace(/^#/, '');
  return (SECTIONS.find((s) => s.id === id)?.id as SectionId | undefined) ?? null;
}

// ---- Providers -------------------------------------------------------------------------------

export const PROVIDER_KINDS: readonly ProviderKind[] = ['OPENROUTER', 'ANTHROPIC', 'OPENAI_COMPATIBLE', 'OLLAMA'];

export const PROVIDER_TITLE: Record<ProviderKind, string> = {
  OPENROUTER: 'OpenRouter',
  ANTHROPIC: 'Anthropic',
  OPENAI_COMPATIBLE: 'OpenAI-compatible endpoint',
  OLLAMA: 'Local models',
};

const PROVIDER_BLURB: Record<ProviderKind, string> = {
  OPENROUTER: 'Claude, GPT, DeepSeek, Gemini and Qwen through one key',
  ANTHROPIC: 'Native API with prompt caching for repeated context',
  OPENAI_COMPATIBLE: 'Any server that speaks the OpenAI API',
  OLLAMA: 'Models running on this computer, at no cost',
};

export const OLLAMA_URL = 'http://localhost:11434';

export type PillTone = 'done' | 'info' | 'error' | 'neutral';

export function providerPill(status: ProviderStatus | null): { label: string; tone: PillTone } {
  switch (status) {
    case 'CONNECTED':
      return { label: 'Connected', tone: 'done' };
    case 'FOUND':
      return { label: 'Found', tone: 'info' };
    case 'ERROR':
      return { label: 'Not reachable', tone: 'error' };
    default:
      return { label: 'Not connected', tone: 'neutral' };
  }
}

export interface ProviderRow {
  kind: ProviderKind;
  provider: Provider | null;
  /** More than one provider of this kind (two OpenAI-compatible servers). */
  several: boolean;
}

/** One row per configured provider, and an empty row for each kind not set up yet. */
export function providerRows(providers: readonly Provider[]): ProviderRow[] {
  const out: ProviderRow[] = [];
  for (const kind of PROVIDER_KINDS) {
    const mine = providers.filter((p) => p.kind === kind).sort((a, b) => a.id.localeCompare(b.id));
    if (!mine.length) out.push({ kind, provider: null, several: false });
    else for (const p of mine) out.push({ kind, provider: p, several: mine.length > 1 });
  }
  return out;
}

export function isReachable(p: Provider | null): boolean {
  return !!p && (p.status === 'CONNECTED' || p.status === 'FOUND');
}

/** The grey line under a provider's name. */
export function providerLine(kind: ProviderKind, p: Provider | null, now: number): string {
  if (kind === 'OLLAMA') {
    const at = `Ollama at ${p?.base_url ?? OLLAMA_URL}`;
    if (!p) return `${PROVIDER_BLURB.OLLAMA} · ${at}`;
    if (!isReachable(p)) return `${at} · not answering`;
    return `${at} · ${p.models.length ? `${plural(p.models.length, 'model')} installed` : 'no models pulled yet'}`;
  }
  const parts: string[] = [PROVIDER_BLURB[kind]];
  if (!p) return parts[0];
  if (kind === 'OPENAI_COMPATIBLE') parts.push(p.base_url);
  if (p.key_ref) parts.push('key in your keychain');
  if (p.status === 'CONNECTED' && p.models.length) parts.push(plural(p.models.length, 'model'));
  if (p.last_tested_at) parts.push(`tested ${ago(p.last_tested_at, now)}`);
  return parts.join(' · ');
}

/** "Updated 3 days ago · 2 rows yours". */
export function pricingLine(prices: readonly ModelPrice[], now: number): string {
  if (!prices.length) return 'No prices yet';
  const latest = Math.max(...prices.map((p) => p.updated_at));
  const mine = prices.filter((p) => p.source === 'USER').length;
  const when = latest > 0 ? `Updated ${ago(latest, now)}` : 'Prices shipped with the app';
  return mine ? `${when} · ${plural(mine, 'row')} yours` : when;
}

// ---- Command policy --------------------------------------------------------------------------

export interface PolicyCard {
  tier: PolicyTier;
  label: string;
  desc: string;
  rules: CommandPolicyRule[];
  locked: boolean;
}

export const TIER_LABEL: Record<PolicyTier, string> = {
  ALLOW: 'Runs right away',
  ASK: 'Asks you first',
  DENY: 'Always blocked',
};

export function policyCards(rules: readonly CommandPolicyRule[]): PolicyCard[] {
  const by = (t: PolicyTier) => rules.filter((r) => r.tier === t).sort((a, b) => a.id - b.id);
  return [
    { tier: 'ALLOW', label: TIER_LABEL.ALLOW, desc: 'Safe toolchain commands, inside the sandbox.', rules: by('ALLOW'), locked: false },
    { tier: 'ASK', label: TIER_LABEL.ASK, desc: 'The task pauses until you approve once or always.', rules: by('ASK'), locked: false },
    { tier: 'DENY', label: TIER_LABEL.DENY, desc: 'Rejected before a process starts and logged as a security alert.', rules: by('DENY'), locked: true },
  ];
}

const norm = (s: string) => s.trim().replace(/\s+/g, ' ');
const head = (s: string) => norm(s).split(' ')[0] ?? '';

/** Why a command cannot be added to `tier`, or null when it can. */
export function patternError(pattern: string, tier: PolicyTier, rules: readonly CommandPolicyRule[]): string | null {
  const p = norm(pattern);
  if (!p) return 'Type a command, like npm run lint';
  if (p.length > 120) return 'Keep it under 120 characters';
  const same = rules.find((r) => norm(r.pattern) === p);
  if (same && same.tier === tier) return 'Already on this list';
  if (same && same.tier === 'DENY') return 'This command is always blocked';
  if (same) return `Already under “${TIER_LABEL[same.tier]}”; remove it there first`;
  const blocked = rules.find((r) => r.tier === 'DENY' && !norm(r.pattern).includes(' ') && norm(r.pattern) === head(p));
  if (blocked) return `${blocked.pattern} is always blocked, with any arguments`;
  return null;
}

/** "Frontend developer · package install · npm install *". */
export function standingLine(s: StandingPermission): string {
  const role = s.role_key.replace(/_/g, ' ').toLowerCase();
  const kind = s.kind.replace(/_/g, ' ').toLowerCase();
  return `${role.charAt(0).toUpperCase()}${role.slice(1)} · ${kind} · ${s.pattern}`;
}

// ---- Values ------------------------------------------------------------------------------------

/** The choices of a select, with the current value kept even when it is not a preset. */
export function withCurrent(options: readonly number[], current: number): number[] {
  return [...new Set([...options, current])].sort((a, b) => a - b);
}

export const TIMEOUT_CHOICES = [30, 60, 120, 300, 600, 1800] as const;
export const RETENTION_CHOICES = [1, 3, 7, 14, 30, 90] as const;

export function seconds(s: number): string {
  return s >= 120 && s % 60 === 0 ? `${s / 60} min` : `${s} s`;
}

export function days(n: number): string {
  return plural(n, 'day');
}

/** "Running since 13:40 · using 21 MB · version 0.1.0". */
export function serviceLine(d: DaemonInfo | null, now: number): string {
  if (!d) return 'Waiting for the service to report in';
  const mb = Math.max(1, Math.round(d.rss_bytes / (1024 * 1024)));
  return `Running since ${dayClock(now - d.uptime_ms, now)} · using ${mb} MB · version ${d.version}`;
}
