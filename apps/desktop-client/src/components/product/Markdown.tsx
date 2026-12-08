// Document renderers (Library viewer, gate deliverables): Markdown with GFM tables and code,
// CSS design tokens as swatches, and images / SVG wireframes.

import { micromark } from 'micromark';
import { gfm, gfmHtml } from 'micromark-extension-gfm';
import { createEffect, createMemo, createSignal, For, Show } from 'solid-js';

const METHODS = new Set(['GET', 'POST', 'PUT', 'PATCH', 'DELETE', 'HEAD', 'OPTIONS']);

/** Markdown to HTML. Raw HTML in the source is escaped and dangerous link protocols dropped. */
export function renderMarkdown(source: string): string {
  return micromark(source, {
    extensions: [gfm()],
    htmlExtensions: [gfmHtml()],
    allowDangerousHtml: false,
    allowDangerousProtocol: false,
  });
}

/** Turns HTTP methods in table cells into method chips (endpoint tables in API docs). */
function decorate(root: HTMLElement): void {
  for (const cell of root.querySelectorAll('td')) {
    const first = cell.firstChild;
    const text = (cell.textContent ?? '').trim();
    const m = /^(GET|POST|PUT|PATCH|DELETE|HEAD|OPTIONS)\b/.exec(text);
    if (!m || !METHODS.has(m[1])) continue;
    // Only when the method starts the cell (as plain text or inline code).
    const host = first && first.nodeType === Node.ELEMENT_NODE && (first as Element).tagName === 'CODE' ? (first as Element) : null;
    const chip = document.createElement('span');
    chip.className = 'method';
    chip.dataset.m = m[1];
    chip.textContent = m[1];
    if (host && host.textContent?.trim() === m[1]) {
      host.replaceWith(chip);
    } else if (first && first.nodeType === Node.TEXT_NODE && first.textContent?.trimStart().startsWith(m[1])) {
      const rest = first.textContent.trimStart().slice(m[1].length);
      first.textContent = rest;
      cell.insertBefore(document.createTextNode(' '), first);
      cell.insertBefore(chip, cell.firstChild);
    }
  }
  for (const a of root.querySelectorAll('a')) {
    a.setAttribute('rel', 'noreferrer noopener');
    a.setAttribute('target', '_blank');
  }
}

export function Markdown(props: { source: string; class?: string; style?: Record<string, string> }) {
  let el!: HTMLDivElement;
  const html = createMemo(() => renderMarkdown(props.source));
  createEffect(() => {
    // micromark's output escapes raw HTML; decorate after each render.
    el.innerHTML = html();
    decorate(el);
  });
  return <div ref={el} class={`md ${props.class ?? ''}`} style={props.style} />;
}

export interface CssToken {
  name: string;
  value: string;
}

/** Custom properties from a stylesheet: `--action: #2F55D4;`. */
export function parseCssTokens(source: string): CssToken[] {
  const out: CssToken[] = [];
  const re = /(--[a-zA-Z0-9-_]+)\s*:\s*([^;]+);/g;
  let m: RegExpExecArray | null;
  while ((m = re.exec(source))) out.push({ name: m[1], value: m[2].trim() });
  return out;
}

function isColour(v: string): boolean {
  return /^(#[0-9a-fA-F]{3,8}|rgba?\(|hsla?\()/.test(v);
}

/** Design tokens as swatches, plus the source. */
export function CssTokens(props: { source: string }) {
  const tokens = createMemo(() => parseCssTokens(props.source));
  const colours = () => tokens().filter((t) => isColour(t.value));
  const others = () => tokens().filter((t) => !isColour(t.value));
  const [showSource, setShowSource] = createSignal(false);
  return (
    <div class="col" style={{ gap: '16px' }}>
      <Show when={colours().length}>
        <div style={{ display: 'grid', 'grid-template-columns': 'repeat(auto-fill, minmax(150px, 1fr))', gap: '10px' }}>
          <For each={colours()}>
            {(t) => (
              <div style={{ border: '1px solid var(--border)', 'border-radius': '10px', overflow: 'hidden', background: 'var(--surface)' }}>
                <span style={{ display: 'block', height: '44px', background: t.value }} />
                <span style={{ display: 'flex', 'flex-direction': 'column', padding: '6px 8px', gap: '1px' }}>
                  <span class="num-mono" style={{ 'font-size': '11.5px', 'font-weight': 600 }}>
                    {t.name}
                  </span>
                  <span class="num-mono" style={{ 'font-size': '11px', color: 'var(--ink-muted)' }}>
                    {t.value}
                  </span>
                </span>
              </div>
            )}
          </For>
        </div>
      </Show>
      <Show when={others().length}>
        <div class="table-wrap">
          <table class="table">
            <thead>
              <tr>
                <th scope="col">Token</th>
                <th scope="col">Value</th>
              </tr>
            </thead>
            <tbody>
              <For each={others()}>
                {(t) => (
                  <tr>
                    <td class="mono" style={{ color: 'var(--ink)' }}>
                      {t.name}
                    </td>
                    <td class="mono">{t.value}</td>
                  </tr>
                )}
              </For>
            </tbody>
          </table>
        </div>
      </Show>
      <div>
        <button type="button" class="link" onClick={() => setShowSource((v) => !v)} aria-expanded={showSource()}>
          {showSource() ? 'Hide the source' : 'Show the source'}
        </button>
        <Show when={showSource()}>
          <pre class="code-block" style={{ 'margin-top': '8px', 'max-height': '360px', overflow: 'auto' }}>
            {props.source}
          </pre>
        </Show>
      </div>
    </div>
  );
}

/** An SVG or image file shown as an image (scripts inside an SVG never run in an <img>). */
export function ImageDoc(props: { source: string; path: string; mime?: string }) {
  const src = createMemo(() => {
    if (props.path.toLowerCase().endsWith('.svg') || props.source.trimStart().startsWith('<svg')) {
      return `data:image/svg+xml;charset=utf-8,${encodeURIComponent(props.source)}`;
    }
    return props.source.startsWith('data:') ? props.source : `data:${props.mime ?? 'image/png'};base64,${props.source}`;
  });
  return (
    <div style={{ border: '1px solid var(--border)', 'border-radius': '12px', background: 'var(--surface-subtle)', padding: '12px', 'text-align': 'center' }}>
      <img src={src()} alt={`Wireframe ${props.path}`} style={{ 'max-width': '100%', height: 'auto' }} />
    </div>
  );
}

/** Picks a renderer from the file extension. */
export function DocumentBody(props: { path: string; source: string }) {
  const ext = () => props.path.toLowerCase().split('.').pop() ?? '';
  return (
    <Show
      when={ext() === 'css'}
      fallback={
        <Show
          when={['svg', 'png', 'jpg', 'jpeg', 'gif', 'webp'].includes(ext())}
          fallback={
            <Show
              when={['md', 'markdown', 'txt', ''].includes(ext()) || ext().length > 5}
              fallback={<pre class="code-block" style={{ 'max-height': '520px', overflow: 'auto' }}>{props.source}</pre>}
            >
              <Markdown source={props.source} />
            </Show>
          }
        >
          <ImageDoc source={props.source} path={props.path} />
        </Show>
      }
    >
      <CssTokens source={props.source} />
    </Show>
  );
}
