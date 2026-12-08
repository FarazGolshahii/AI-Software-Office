import { createMemo, createSignal, For, Index, Show } from 'solid-js';
import { now } from '../../stores/office';
import { createAgentStream, type StreamView } from '../../stores/streams';

export type LineKind = 'add' | 'del' | 'hunk' | 'ctx' | 'thought';

/** Colours a streamed line the way the design does: diff marks, test ticks, hunks. */
export function lineKind(text: string): LineKind {
  if (/^\+(?!\+\+)/.test(text) || /^\s*✓/.test(text)) return 'add';
  if (/^-(?!--)/.test(text) || /^\s*(✕|✗|×)/.test(text) || /^\s+expected .*received/.test(text)) return 'del';
  if (/^@@/.test(text) || /^\d+ passed/.test(text)) return 'hunk';
  return 'ctx';
}

/** The last `n` lines, ending with the one still being written. */
export function tail(view: StreamView | null, n: number): string[] {
  if (!view || n <= 0) return [];
  const { lines, partial } = view;
  const out = lines.slice(Math.max(0, lines.length - (partial ? n - 1 : n)));
  if (partial) out.push(partial);
  return out;
}

/** Streaming until three seconds after the last chunk. */
export function isStreaming(lastChunkAt: number, at: number): boolean {
  return lastChunkAt > 0 && at - lastChunkAt < 3000;
}

/**
 * The side panel's mini live stream (Main "Live work"): Code / Reasoning tabs, the file being
 * written, the last lines with diff colours and a blinking caret.
 */
export function MiniLiveStream(props: { agentId: string; codeLabel?: string; fallbackThought?: string | null }) {
  const stream = createAgentStream(() => props.agentId);
  const [tab, setTab] = createSignal<'code' | 'think'>('code');
  const active = createMemo(() => {
    stream.version();
    return stream.mirror.activeFile();
  });
  const lines = createMemo(() => {
    stream.version();
    if (tab() === 'code') return tail(active(), 7).map((t) => ({ text: t, kind: lineKind(t) }));
    const t = tail(stream.mirror.thought, 6).filter((l) => l.trim());
    if (!t.length && props.fallbackThought) return [{ text: `› ${props.fallbackThought}`, kind: 'thought' as const }];
    return t.map((l) => ({ text: `› ${l}`, kind: 'thought' as const }));
  });
  const streaming = () => isStreaming(stream.info().lastChunkAt, now());
  const head = () => (tab() === 'code' ? (active()?.path ?? 'No file open yet') : 'Reasoning · live');
  return (
    <div class="col" style={{ gap: '10px' }}>
      <div class="row row--between">
        <span class="overline">Live work</span>
        <div role="tablist" aria-label="Live work view" style={{ display: 'inline-flex', gap: '2px' }}>
          <For each={[{ key: 'code' as const, label: props.codeLabel ?? 'Code' }, { key: 'think' as const, label: 'Reasoning' }]}>
            {(t) => (
              <button
                type="button"
                role="tab"
                aria-selected={tab() === t.key ? 'true' : 'false'}
                onClick={() => setTab(t.key)}
                style={{
                  height: '28px',
                  padding: '0 10px',
                  border: 0,
                  'border-radius': '8px',
                  background: tab() === t.key ? 'var(--surface-muted)' : 'transparent',
                  color: tab() === t.key ? 'var(--ink)' : 'var(--ink-muted)',
                  font: '600 12.5px/1 var(--font-ui)',
                  cursor: 'pointer',
                }}
              >
                {t.label}
              </button>
            )}
          </For>
        </div>
      </div>
      <div class="stream" role="log" aria-live="off" aria-label={`${head()}, live`}>
        <div class="stream__head">
          <span class="stream__path">{head()}</span>
          <span class="stream__state" data-idle={streaming() ? 'false' : 'true'}>
            <i aria-hidden="true" />
            {streaming() ? `Streaming${stream.info().tokensPerSecond ? ` · ${stream.info().tokensPerSecond} tok/s` : ''}` : 'Quiet'}
          </span>
        </div>
        <div class="stream__lines">
          <Show when={lines().length} fallback={<span data-kind="ctx" style={{ color: '#8B8F99' }}>Waiting for the next tokens…</span>}>
            {/* By position: the rows stay and only their text changes as lines scroll through. */}
            <Index each={lines()}>{(l) => <span data-kind={l().kind}>{l().text || ' '}</span>}</Index>
          </Show>
          <span>
            <span class="caret" aria-hidden="true" />
          </span>
        </div>
      </div>
    </div>
  );
}
