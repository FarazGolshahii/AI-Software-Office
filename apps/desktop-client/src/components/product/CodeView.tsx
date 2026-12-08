// Read-only code view on CodeMirror 6 (plan P2.9): the inspector's streaming file, gate
// deliverables and turn diffs. A streaming file is followed in small edits (codeStream.ts): new
// lines are appended and the lines that left the 5,000-line buffer are dropped from the top, so
// the syntax tree is reused, and a long run of new lines is taken a few dozen at a time, each
// in a task of its own, so the page keeps its frames while a full file streams in (TC-UI-01).

import { css } from '@codemirror/lang-css';
import { html } from '@codemirror/lang-html';
import { javascript } from '@codemirror/lang-javascript';
import { json } from '@codemirror/lang-json';
import { markdown } from '@codemirror/lang-markdown';
import { python } from '@codemirror/lang-python';
import { rust } from '@codemirror/lang-rust';
import { HighlightStyle, syntaxHighlighting, type LanguageSupport } from '@codemirror/language';
import { Compartment, EditorState, type Extension, type Text, type Transaction } from '@codemirror/state';
import { EditorView, lineNumbers } from '@codemirror/view';
import { tags as t } from '@lezer/highlight';
import { createEffect, on, onCleanup, onMount } from 'solid-js';
import { streamEdit, streamStep, streamText, heldAll, type HeldStream, type StreamSource } from './codeStream';

/** Language support from a file name. */
export function languageFor(path: string | null | undefined): LanguageSupport | null {
  const ext = (path ?? '').toLowerCase().split('.').pop() ?? '';
  switch (ext) {
    case 'ts':
      return javascript({ typescript: true });
    case 'tsx':
      return javascript({ typescript: true, jsx: true });
    case 'js':
    case 'mjs':
    case 'cjs':
      return javascript();
    case 'jsx':
      return javascript({ jsx: true });
    case 'css':
    case 'scss':
      return css();
    case 'html':
    case 'htm':
    case 'svg':
      return html();
    case 'json':
      return json();
    case 'md':
    case 'markdown':
      return markdown();
    case 'py':
      return python();
    case 'rs':
      return rust();
    default:
      return null;
  }
}

/**
 * Syntax colours from the design tokens (shared with the merge view). Names (variables,
 * properties, attributes) keep the text colour, as in the design: a style for them would wrap
 * each one in a span of its own, which a streaming file redraws many times a second.
 */
export const highlight = HighlightStyle.define([
  { tag: [t.keyword, t.modifier, t.controlKeyword, t.operatorKeyword, t.definitionKeyword, t.moduleKeyword], color: 'var(--code-keyword)' },
  { tag: [t.string, t.special(t.string), t.regexp], color: 'var(--code-string)' },
  { tag: [t.comment, t.lineComment, t.blockComment], color: 'var(--ink-muted)', fontStyle: 'italic' },
  { tag: [t.number, t.bool, t.null, t.atom], color: 'var(--code-keyword)' },
  { tag: [t.typeName, t.className], color: 'var(--decision-ink)' },
  { tag: [t.heading], fontWeight: '600' },
  { tag: [t.link, t.url], color: 'var(--action-ink)', textDecoration: 'underline' },
  { tag: [t.tagName], color: 'var(--code-keyword)' },
]);

/** Editor chrome from the design tokens (shared with the merge view). */
export const theme = EditorView.theme({
  '&': {
    fontFamily: 'var(--font-mono)',
    fontSize: '12px',
    color: 'var(--ink)',
    backgroundColor: 'var(--surface)',
  },
  '.cm-scroller': { fontFamily: 'var(--font-mono)', lineHeight: '20px' },
  '.cm-content': { padding: '10px 0', caretColor: 'transparent' },
  '.cm-gutters': { backgroundColor: 'transparent', border: 'none', color: 'var(--code-line-no)' },
  '.cm-lineNumbers .cm-gutterElement': { padding: '0 12px 0 8px', minWidth: '36px' },
  '&.cm-focused': { outline: 'none' },
  '.cm-line': { padding: '0 16px 0 0' },
});

export interface CodeViewProps {
  /**
   * Text to show. When it extends the previous text the view appends; when `firstLine` moved on
   * as well, it also drops the lines that left the top; otherwise it replaces.
   */
  text?: string;
  /** A live stream to follow instead of `text`: the inspector's file as an agent writes it. */
  stream?: StreamSource | null;
  path?: string | null;
  /** Number of the first line of `text`, 1-based. A stream carries its own. */
  firstLine?: number;
  /** Every line was written in this turn: green wash and "+" line numbers. */
  added?: boolean;
  /** Keep the newest line in view while streaming. */
  follow?: boolean;
  /** Blinking caret after the last character. */
  caret?: boolean;
  /** Wrap long lines (the default). A streaming view keeps them whole, which is cheaper to lay out. */
  wrap?: boolean;
  maxHeight?: string;
  label?: string;
}

/** How long after a wheel turn, touch or key press a scroll counts as the reader's own. */
const USER_SCROLL_MS = 600;

/** Steps parsed before the screen is updated even if lines are still waiting (a fast stream). */
const STEPS_PER_UPDATE = 4;

/**
 * The editor reads the page's selection after every redraw. When the page has no selection at
 * all, Chromium lays the page out again to answer, so a view that redraws 30 times a second
 * would force 30 layouts a second. A collapsed selection at the top of the page, where reading
 * starts anyway, is invisible and lets the browser answer from its cache.
 */
function keepSelection(doc: Document): void {
  const selection = doc.getSelection();
  if (selection && selection.rangeCount === 0 && doc.body) selection.collapse(doc.body, 0);
}

export function CodeView(props: CodeViewProps) {
  let host!: HTMLDivElement;
  let view: EditorView | undefined;
  const lang = new Compartment();
  const gutter = new Compartment();
  let stuckToBottom = true;
  // What the editor shows, kept here so an update never reads the whole document back: the
  // text (text mode) or the part of the stream (stream mode), and the number of its first line.
  let shown = props.text ?? '';
  let held: HeldStream | null = props.stream ? heldAll(props.stream) : null;
  let firstNumber = props.stream ? props.stream.first + 1 : (props.firstLine ?? 1);
  let timer: ReturnType<typeof setTimeout> | undefined;

  // Line numbers read the offset when they are drawn; every edit that moves it also changes the
  // document, which redraws them.
  const numbers = (): Extension => lineNumbers({ formatNumber: (n) => `${props.added ? '+' : ''}${n + firstNumber - 1}` });
  // Following keeps the newest line in view from its start, so a long line (one still being
  // written, or the one a page opening mid-turn finds) does not pull the others sideways.
  const toEnd = (doc: Text) => EditorView.scrollIntoView(props.wrap === false ? doc.lineAt(doc.length).from : doc.length, { y: 'end' });

  onMount(() => {
    view = new EditorView({
      parent: host,
      state: EditorState.create({
        doc: props.stream ? streamText(props.stream) : shown,
        extensions: [
          EditorState.readOnly.of(true),
          EditorView.editable.of(false),
          EditorView.contentAttributes.of({ 'aria-label': props.label ?? 'Code', 'aria-readonly': 'true' }),
          gutter.of(numbers()),
          lang.of(languageFor(props.path) ?? []),
          syntaxHighlighting(highlight),
          theme,
          props.wrap === false ? [] : EditorView.lineWrapping,
        ],
      }),
    });
    // Read-only code has nothing to focus inside, so the scroller itself takes the keyboard: Tab
    // reaches it and the arrow keys scroll it, through lines too long for the view as well.
    const s = view.scrollDOM;
    s.tabIndex = 0;
    s.setAttribute('role', 'region');
    createEffect(() => s.setAttribute('aria-label', props.label ?? 'Code'));
    // Only the reader's own scrolling decides whether the view keeps following the newest line:
    // the editor moves the scroll position itself whenever lines come and go above the fold.
    let inputAt = -Infinity;
    let pressed = false;
    const input = () => (inputAt = performance.now());
    const press = () => ((pressed = true), input());
    const release = () => {
      if (pressed) (pressed = false), input();
    };
    s.addEventListener('wheel', input, { passive: true });
    s.addEventListener('touchmove', input, { passive: true });
    s.addEventListener('keydown', input);
    s.addEventListener('pointerdown', press);
    window.addEventListener('pointerup', release);
    window.addEventListener('pointercancel', release);
    s.addEventListener('scroll', () => {
      if (!pressed && performance.now() - inputAt > USER_SCROLL_MS) return;
      stuckToBottom = s.scrollHeight - s.scrollTop - s.clientHeight < 24;
    });
    onCleanup(() => {
      window.removeEventListener('pointerup', release);
      window.removeEventListener('pointercancel', release);
    });
    if (props.follow) {
      keepSelection(host.ownerDocument);
      view.dispatch({ effects: toEnd(view.state.doc) });
    }
  });

  // Stream mode. Each step is parsed in a task of its own (building a transaction's state is
  // what parses its lines), and the steps reach the screen together, in one more task, once the
  // editor has caught up. One screen update draws only the lines that end up in view, where an
  // update per step would draw every line that streamed past.
  let pending: Transaction[] = [];
  // What the screen shows; `held` runs ahead of it while steps are pending.
  let shownHeld = held;
  // The stream the last step went towards, and whether it left lines waiting.
  let seen = props.stream;
  let behind = false;
  const show = () => {
    if (!view) return;
    if (!pending.length) {
      shownHeld = held;
      return;
    }
    const trs = pending;
    pending = [];
    if (trs[0].startState !== view.state) {
      // The editor changed in between: take the steps again from what it shows.
      held = shownHeld;
      later();
      return;
    }
    const last = trs[trs.length - 1].state;
    // Scrolling is part of the same update, measured with it instead of in a frame of its own.
    if (props.follow && stuckToBottom) trs.push(last.update({ effects: toEnd(last.doc) }));
    shownHeld = held;
    firstNumber = (held?.first ?? 0) + 1;
    view.dispatch(trs);
  };
  const work = () => {
    timer = undefined;
    const src = props.stream;
    if (!view || !src) return;
    if (pending.length < STEPS_PER_UPDATE) {
      const base = pending.length ? pending[pending.length - 1].state : view.state;
      const next = streamStep(base.doc, held, src);
      seen = src;
      behind = next?.more ?? false;
      if (next) {
        held = next.held;
        if (next.changes.length) {
          const tr = base.update({ changes: next.changes });
          void tr.state; // parse now, in this task
          pending.push(tr);
        }
        later();
        return;
      }
    }
    // Caught up, or enough steps for one screen update.
    show();
    if (behind || props.stream !== seen) later();
  };
  const later = () => {
    if (timer === undefined) timer = setTimeout(work, 0);
  };
  createEffect(
    on(
      () => props.stream,
      (src) => {
        // The editor catches up in tasks of its own, after the one that brought the lines.
        if (src) later();
      },
      { defer: true },
    ),
  );
  onCleanup(() => {
    clearTimeout(timer);
    pending = [];
  });

  // Text mode.
  createEffect(
    on(
      () => [props.text, props.firstLine ?? 1] as const,
      ([text, first]) => {
        if (!view || props.stream || text === undefined) return;
        const edit = streamEdit(view.state.doc, shown, firstNumber, text, first);
        const renumber = first !== firstNumber;
        shown = text;
        firstNumber = first;
        if (edit) {
          const tr = view.state.update({ changes: edit.changes });
          view.dispatch(props.follow && stuckToBottom ? [tr, tr.state.update({ effects: toEnd(tr.state.doc) })] : [tr]);
        } else if (renumber) {
          view.dispatch({ effects: gutter.reconfigure(numbers()) });
        }
      },
      { defer: true },
    ),
  );
  // Other changes go after the pending steps, so those still start from what the editor holds.
  createEffect(
    on(
      () => props.path,
      (p) => {
        show();
        view?.dispatch({ effects: lang.reconfigure(languageFor(p) ?? []) });
      },
      { defer: true },
    ),
  );
  createEffect(
    on(
      () => props.added,
      () => {
        show();
        view?.dispatch({ effects: gutter.reconfigure(numbers()) });
      },
      { defer: true },
    ),
  );
  onCleanup(() => view?.destroy());

  return (
    <div
      ref={host}
      class="code-view"
      data-added={props.added ? 'true' : 'false'}
      data-caret={props.caret ? 'true' : 'false'}
      style={{ 'max-height': props.maxHeight ?? '360px' }}
    />
  );
}
