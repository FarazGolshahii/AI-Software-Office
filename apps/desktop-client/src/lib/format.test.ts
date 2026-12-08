// Formatting rules from the design (docs/implementation_plan.md §3.3): every number on screen
// goes through these.

import { describe, expect, it } from 'vitest';
import {
  ago,
  bytes,
  clock,
  clockSeconds,
  count,
  dayClock,
  duration,
  elapsed,
  formatMb,
  humanize,
  initial,
  listJoin,
  modelLabel,
  money,
  moneyPerHour,
  moneyRange,
  moneyShort,
  percent,
  plural,
  taskKey,
  tokens,
  tokensShort,
} from './format';

describe('money', () => {
  it('shows cents, three decimals below a cent, and groups thousands', () => {
    expect(money(1.42)).toBe('$1.42');
    expect(money(0.002)).toBe('$0.002');
    expect(money(0.0004)).toBe('$0.000');
    expect(money(1204.5)).toBe('$1,204.50');
    expect(money(0)).toBe('$0.00');
    expect(money(-3.5)).toBe('−$3.50');
    expect(money(null)).toBe('$0.00');
    expect(money(Number.NaN)).toBe('$0.00');
  });

  it('drops .00 on presets, adds /h to rates and shares the $ in ranges', () => {
    expect(moneyShort(5)).toBe('$5');
    expect(moneyShort(1200)).toBe('$1,200');
    expect(moneyShort(2.5)).toBe('$2.50');
    expect(moneyPerHour(4.56)).toBe('$4.56/h');
    expect(moneyRange(2.6, 3.1)).toBe('$2.60–3.10');
    expect(moneyRange(2, 2.001)).toBe('$2.00');
  });
});

describe('counts', () => {
  it('groups counts and tokens', () => {
    expect(count(24180)).toBe('24,180');
    expect(count(undefined)).toBe('0');
    expect(tokens(24180, 16500, 1240)).toBe('24,180 in · 16,500 cached · 1,240 out');
    expect(tokensShort(999)).toBe('999');
    expect(tokensShort(1240)).toBe('1.2k');
    expect(tokensShort(24_200)).toBe('24k');
    expect(tokensShort(1_300_000)).toBe('1.3M');
  });

  it('writes percentages, sizes, keys and plurals', () => {
    expect(percent(0.42)).toBe('42%');
    expect(percent(0.4567, 1)).toBe('45.7%');
    expect(percent(-1)).toBe('0%');
    expect(bytes(512)).toBe('512 B');
    expect(bytes(1536)).toBe('1.5 KB');
    expect(bytes(20 * 1024)).toBe('20 KB');
    expect(bytes(2.4 * 1024 * 1024)).toBe('2.4 MB');
    expect(formatMb(500)).toBe('500 MB');
    expect(formatMb(12.4 * 1024)).toBe('12.4 GB');
    expect(formatMb(150 * 1024)).toBe('150 GB');
    expect(formatMb(Number.NaN)).toBe('—');
    expect(taskKey(111)).toBe('TSK-111');
    expect(plural(1, 'task')).toBe('1 task');
    expect(plural(3, 'task')).toBe('3 tasks');
    expect(plural(2, 'person', 'people')).toBe('2 people');
  });
});

describe('time', () => {
  const at = (h: number, m: number, s = 0, day = 6) => new Date(2026, 11, day, h, m, s).getTime();

  it('shows clock times and elapsed time', () => {
    expect(clock(at(7, 5))).toBe('07:05');
    expect(clock(null)).toBe('--:--');
    expect(clockSeconds(at(7, 5, 9))).toBe('07:05:09');
    expect(clockSeconds(undefined)).toBe('--:--:--');
    expect(elapsed(372_000)).toBe('06:12');
    expect(elapsed(3_723_000)).toBe('1:02:03');
    expect(elapsed(-5)).toBe('00:00');
  });

  it('rounds durations to what a person would say', () => {
    expect(duration(45_000)).toBe('45 s');
    expect(duration(18 * 60_000)).toBe('18 min');
    expect(duration(72 * 60_000)).toBe('1 h 12 min');
    expect(duration(120 * 60_000)).toBe('2 h');
    expect(duration(90_000, true)).toBe('~2 min');
    const now = at(14, 10);
    expect(ago(now - 10_000, now)).toBe('just now');
    expect(ago(now - 3 * 60_000, now)).toBe('3 min ago');
  });

  it('labels other days by weekday, and older ones by date', () => {
    const now = at(14, 10);
    expect(dayClock(at(9, 5), now)).toBe('09:05');
    expect(dayClock(at(9, 5, 0, 4), now)).toBe('Fri 09:05');
    expect(dayClock(at(9, 5, 0, 1) - 20 * 24 * 3600_000, now)).toBe('11 Nov');
  });
});

describe('words', () => {
  it('joins lists, humanizes engine words and takes initials', () => {
    expect(listJoin([])).toBe('');
    expect(listJoin(['Kai'])).toBe('Kai');
    expect(listJoin(['Kai', 'Omar', 'Ravi'])).toBe('Kai, Omar and Ravi');
    expect(listJoin(['retry', 'reassign'], 'or')).toBe('retry or reassign');
    expect(humanize('PAUSED_HITL')).toBe('Paused hitl');
    expect(humanize('BACKEND_DEV')).toBe('Backend dev');
    expect(initial(' kai')).toBe('K');
    expect(initial('')).toBe('?');
  });

  it('turns model ids into names', () => {
    expect(modelLabel('anthropic/claude-sonnet-5')).toBe('Claude Sonnet 5');
    expect(modelLabel('openai/gpt-5-mini')).toBe('GPT 5 Mini');
    expect(modelLabel('deepseek/deepseek-v4')).toBe('DeepSeek V4');
    expect(modelLabel('google/gemini-flash-lite')).toBe('Gemini Flash-Lite');
    expect(modelLabel('llama3')).toBe('Llama3');
    expect(modelLabel(null)).toBe('No model');
  });
});
