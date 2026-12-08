// Formatting rules from the design (docs/implementation_plan.md §3.3, "Formatting rules").
// Every number on screen goes through here and is rendered in the mono face.

const grouped = new Intl.NumberFormat('en-US', { maximumFractionDigits: 0 });

/** `$1.42`; three decimals below one cent (`$0.002`); thousands grouped (`$1,204.50`). */
export function money(usd: number | null | undefined): string {
  const v = Number.isFinite(usd) ? (usd as number) : 0;
  const sign = v < 0 ? '−' : '';
  const a = Math.abs(v);
  if (a > 0 && a < 0.01) {
    // 0.0004 still shows as $0.000 rather than vanishing into $0.00.
    return `${sign}$${a.toFixed(3)}`;
  }
  const [whole, cents] = a.toFixed(2).split('.');
  return `${sign}$${grouped.format(Number(whole))}.${cents}`;
}

/** Money without the trailing `.00` for round figures: `$5`, `$2.50`. Used on presets. */
export function moneyShort(usd: number): string {
  return Number.isInteger(usd) ? `$${grouped.format(usd)}` : money(usd);
}

/** `$4.56/h`. */
export function moneyPerHour(usd: number): string {
  return `${money(usd)}/h`;
}

/** `$2.60–3.10`: the second figure drops its `$`. */
export function moneyRange(low: number, high: number): string {
  if (Math.abs(high - low) < 0.005) return money(low);
  return `${money(low)}–${money(high).replace('$', '')}`;
}

/** `24,180`. */
export function count(n: number | null | undefined): string {
  return grouped.format(Number.isFinite(n) ? (n as number) : 0);
}

/** `24,180 in · 16,500 cached · 1,240 out`. */
export function tokens(input: number, cached: number, output: number): string {
  return `${count(input)} in · ${count(cached)} cached · ${count(output)} out`;
}

/** Compact token count for tight spaces: `24.2k`, `1.3M`. */
export function tokensShort(n: number): string {
  if (n < 1000) return String(Math.round(n));
  if (n < 1_000_000) return `${(n / 1000).toFixed(n < 10_000 ? 1 : 0)}k`;
  return `${(n / 1_000_000).toFixed(1)}M`;
}

const pad = (n: number) => String(n).padStart(2, '0');

/** `14:10` in local time. */
export function clock(ms: number | null | undefined): string {
  if (ms == null || !Number.isFinite(ms)) return '--:--';
  const d = new Date(ms);
  return `${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

/** `14:10:05` (ledger rows). */
export function clockSeconds(ms: number | null | undefined): string {
  if (ms == null || !Number.isFinite(ms)) return '--:--:--';
  const d = new Date(ms);
  return `${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`;
}

/** Elapsed as `06:12` (mm:ss), or `1:02:03` past an hour. */
export function elapsed(ms: number): string {
  const total = Math.max(0, Math.floor(ms / 1000));
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  return h > 0 ? `${h}:${pad(m)}:${pad(s)}` : `${pad(m)}:${pad(s)}`;
}

/** `18 min`, `45 s`, `1 h 12 min`. `approx` prefixes `~`. */
export function duration(ms: number, approx = false): string {
  const prefix = approx ? '~' : '';
  const s = Math.max(0, Math.round(ms / 1000));
  if (s < 60) return `${prefix}${s} s`;
  const min = Math.round(s / 60);
  if (min < 60) return `${prefix}${min} min`;
  const h = Math.floor(min / 60);
  const rest = min % 60;
  return rest ? `${prefix}${h} h ${rest} min` : `${prefix}${h} h`;
}

/** `3 min ago`, `just now`, `2 h ago`. */
export function ago(ms: number, now: number): string {
  const d = Math.max(0, now - ms);
  if (d < 45_000) return 'just now';
  return `${duration(d)} ago`;
}

/** `TSK-111` from a sequence number (the daemon also sends `task.key`). */
export function taskKey(seq: number): string {
  return `TSK-${seq}`;
}

/** `42%`. */
export function percent(fraction: number, digits = 0): string {
  return `${(Math.max(0, fraction) * 100).toFixed(digits)}%`;
}

/** File size: `2.4 MB`. */
export function bytes(n: number): string {
  if (n < 1024) return `${n} B`;
  const units = ['KB', 'MB', 'GB', 'TB'];
  let v = n / 1024;
  let i = 0;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i++;
  }
  return `${v.toFixed(v < 10 ? 1 : 0)} ${units[i]}`;
}

/** First letter of a name for avatar tokens. */
export function initial(name: string): string {
  const c = name.trim().charAt(0);
  return c ? c.toUpperCase() : '?';
}

/** `Kai, Omar and Ravi`. */
export function listJoin(items: readonly string[], conjunction = 'and'): string {
  if (items.length <= 1) return items[0] ?? '';
  return `${items.slice(0, -1).join(', ')} ${conjunction} ${items[items.length - 1]}`;
}

/** `1 task`, `3 tasks`. */
export function plural(n: number, one: string, many = `${one}s`): string {
  return `${n} ${n === 1 ? one : many}`;
}

/** Sentence case for engine words: `PAUSED_HITL` → `Paused hitl`, `BACKEND_DEV` → `Backend dev`. */
export function humanize(key: string): string {
  const s = key.replace(/[_-]+/g, ' ').trim().toLowerCase();
  return s.charAt(0).toUpperCase() + s.slice(1);
}

/** `Mon 14:10` style label for dates other than today; `14:10` for today. */
export function dayClock(ms: number, now: number): string {
  const d = new Date(ms);
  const n = new Date(now);
  if (d.toDateString() === n.toDateString()) return clock(ms);
  const days = ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat'];
  const months = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];
  if (now - ms < 6 * 24 * 3600_000) return `${days[d.getDay()]} ${clock(ms)}`;
  return `${d.getDate()} ${months[d.getMonth()]}`;
}

/** A model id as a name, without the provider prefix: `anthropic/claude-sonnet-5` → `Claude Sonnet 5`. */
export function modelLabel(id: string | null | undefined): string {
  if (!id) return 'No model';
  const tail = id.includes('/') ? id.slice(id.lastIndexOf('/') + 1) : id;
  return tail
    .replace(/[-_]/g, ' ')
    .replace(/\b([a-z])/g, (c) => c.toUpperCase())
    .replace(/\bGpt\b/g, 'GPT')
    // Spelled as their makers spell them (and the artboards): "DeepSeek V4", "Gemini Flash-Lite".
    .replace(/\bDeepseek\b/g, 'DeepSeek')
    .replace(/\bFlash Lite\b/g, 'Flash-Lite')
    .replace(/\bV(\d)/g, 'V$1');
}

/** Provider names as people say them (Settings, pricing). */
export const PROVIDER_LABEL: Readonly<Record<'OPENROUTER' | 'ANTHROPIC' | 'OPENAI_COMPATIBLE' | 'OLLAMA', string>> = {
  OPENROUTER: 'OpenRouter',
  ANTHROPIC: 'Anthropic',
  OPENAI_COMPATIBLE: 'OpenAI-compatible',
  OLLAMA: 'Ollama (local)',
};

/** Disk space from MiB: `500 MB`, `12.4 GB`. */
export function formatMb(mb: number): string {
  if (!Number.isFinite(mb)) return '—';
  if (mb < 1024) return `${Math.round(mb)} MB`;
  const gb = mb / 1024;
  return `${gb >= 100 ? Math.round(gb) : gb.toFixed(1)} GB`;
}
