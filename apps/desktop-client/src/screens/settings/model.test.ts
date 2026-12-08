import { describe, expect, it } from 'vitest';
import type { CommandPolicyRule, ModelPrice, Provider } from '../../protocol';
import { patternError, policyCards, pricingLine, providerLine, providerPill, providerRows, sectionFromHash, serviceLine, standingLine, withCurrent } from './model';

const NOW = Date.UTC(2026, 11, 6, 15, 0, 0);
const HOUR = 3_600_000;

function provider(id: string, kind: Provider['kind'], extra: Partial<Provider> = {}): Provider {
  return {
    id,
    kind,
    display_name: id,
    base_url: 'https://openrouter.ai/api/v1',
    key_ref: `${id}_default`,
    status: 'CONNECTED',
    last_tested_at: null,
    models: [],
    ...extra,
  };
}

let ruleId = 0;
const rule = (tier: CommandPolicyRule['tier'], pattern: string, locked = false): CommandPolicyRule => {
  ruleId += 1;
  return { id: ruleId, tier, pattern, locked, source: 'SEED' };
};

describe('settings sections', () => {
  it('reads a section from the location hash', () => {
    expect(sectionFromHash('#policy')).toBe('policy');
    expect(sectionFromHash('daemon')).toBe('daemon');
    expect(sectionFromHash('#nowhere')).toBeNull();
    expect(sectionFromHash('')).toBeNull();
  });
});

describe('providers', () => {
  it('lists each kind once, and every server of a kind that has several', () => {
    const rows = providerRows([
      provider('openrouter', 'OPENROUTER'),
      provider('lab-b', 'OPENAI_COMPATIBLE'),
      provider('lab-a', 'OPENAI_COMPATIBLE'),
    ]);
    expect(rows.map((r) => [r.kind, r.provider?.id ?? null, r.several])).toEqual([
      ['OPENROUTER', 'openrouter', false],
      ['ANTHROPIC', null, false],
      ['OPENAI_COMPATIBLE', 'lab-a', true],
      ['OPENAI_COMPATIBLE', 'lab-b', true],
      ['OLLAMA', null, false],
    ]);
  });

  it('names the connection state', () => {
    expect(providerPill('CONNECTED')).toEqual({ label: 'Connected', tone: 'done' });
    expect(providerPill('FOUND')).toEqual({ label: 'Found', tone: 'info' });
    expect(providerPill('ERROR').tone).toBe('error');
    expect(providerPill(null).label).toBe('Not connected');
  });

  it('describes a provider in one line', () => {
    expect(providerLine('ANTHROPIC', null, NOW)).toBe('Native API with prompt caching for repeated context');
    expect(providerLine('OPENROUTER', provider('openrouter', 'OPENROUTER', { models: ['a', 'b'], last_tested_at: NOW - 2 * HOUR }), NOW)).toBe(
      'Claude, GPT, DeepSeek, Gemini and Qwen through one key · key in your keychain · 2 models · tested 2 h ago',
    );
    const ollama = provider('ollama', 'OLLAMA', { base_url: 'http://localhost:11434', key_ref: null, status: 'FOUND', models: ['qwen3', 'llama4', 'phi5'] });
    expect(providerLine('OLLAMA', ollama, NOW)).toBe('Ollama at http://localhost:11434 · 3 models installed');
    expect(providerLine('OLLAMA', { ...ollama, status: 'ERROR' }, NOW)).toBe('Ollama at http://localhost:11434 · not answering');
  });

  it('dates the pricing table and counts your rows', () => {
    const price = (source: ModelPrice['source'], updated_at: number): ModelPrice => ({
      model_id: `m${updated_at}`,
      provider_kind: 'OPENROUTER',
      input_per_mtok: 1,
      cached_input_per_mtok: 0.1,
      output_per_mtok: 4,
      updated_at,
      source,
    });
    expect(pricingLine([], NOW)).toBe('No prices yet');
    expect(pricingLine([price('SEED', 0)], NOW)).toBe('Prices shipped with the app');
    expect(pricingLine([price('SEED', 0), price('USER', NOW - 3 * 24 * HOUR)], NOW)).toMatch(/^Updated .* ago · 1 row yours$/);
  });
});

describe('command policy', () => {
  const rules = [rule('ALLOW', 'cargo test'), rule('ASK', 'npm install <pkg>'), rule('DENY', 'sudo', true), rule('DENY', 'git push --force', true), rule('ALLOW', 'npm test')];

  it('groups rules into the three cards, the deny list locked', () => {
    const cards = policyCards(rules);
    expect(cards.map((c) => [c.tier, c.rules.map((r) => r.pattern), c.locked])).toEqual([
      ['ALLOW', ['cargo test', 'npm test'], false],
      ['ASK', ['npm install <pkg>'], false],
      ['DENY', ['sudo', 'git push --force'], true],
    ]);
  });

  it('refuses empty, duplicate and blocked commands', () => {
    expect(patternError('  ', 'ALLOW', rules)).toMatch(/^Type a command/);
    expect(patternError('cargo  test', 'ALLOW', rules)).toBe('Already on this list');
    expect(patternError('cargo test', 'ASK', rules)).toBe('Already under “Runs right away”; remove it there first');
    expect(patternError('git push --force', 'ALLOW', rules)).toBe('This command is always blocked');
    expect(patternError('sudo apt install curl', 'ASK', rules)).toBe('sudo is always blocked, with any arguments');
    expect(patternError('git push origin', 'ALLOW', rules)).toBeNull();
    expect(patternError('npm run lint', 'ALLOW', rules)).toBeNull();
    expect(patternError('x'.repeat(121), 'ALLOW', rules)).toBe('Keep it under 120 characters');
  });

  it('describes a standing approval', () => {
    expect(standingLine({ id: 1, project_id: 'p', role_key: 'FRONTEND_DEV', kind: 'PACKAGE_INSTALL', pattern: 'npm install *', created_at: 0 })).toBe(
      'Frontend dev · package install · npm install *',
    );
  });
});

describe('values', () => {
  it('keeps the current value among the choices', () => {
    expect(withCurrent([30, 60, 120], 90)).toEqual([30, 60, 90, 120]);
    expect(withCurrent([30, 60, 120], 60)).toEqual([30, 60, 120]);
  });

  it('describes the running service', () => {
    expect(serviceLine(null, NOW)).toBe('Waiting for the service to report in');
    const line = serviceLine({ version: '0.1.0', protocol: 1, pid: 4242, uptime_ms: 80 * 60_000, rss_bytes: 21 * 1024 * 1024, clients: 1, active_streams: 0 }, NOW);
    expect(line).toMatch(/^Running since \d\d:\d\d · using 21 MB · version 0\.1\.0$/);
  });
});
