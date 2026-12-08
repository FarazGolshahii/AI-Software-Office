// Side-by-side merge view (plan P2.20 "Review the diff"): the file as the project started on
// the left, the integration branch on the right, unchanged stretches collapsed. Read-only.

import { MergeView } from '@codemirror/merge';
import { syntaxHighlighting } from '@codemirror/language';
import { EditorState, type Extension } from '@codemirror/state';
import { EditorView, lineNumbers } from '@codemirror/view';
import { createEffect, on, onCleanup, onMount } from 'solid-js';
import { highlight, languageFor, theme } from './CodeView';

function readOnly(path: string, label: string): Extension[] {
  return [
    EditorState.readOnly.of(true),
    EditorView.editable.of(false),
    EditorView.contentAttributes.of({ 'aria-label': label, 'aria-readonly': 'true' }),
    lineNumbers(),
    languageFor(path) ?? [],
    syntaxHighlighting(highlight),
    theme,
    EditorView.lineWrapping,
  ];
}

export function SideBySideDiff(props: { path: string; before: string; after: string; maxHeight?: string }) {
  let host!: HTMLDivElement;
  let view: MergeView | undefined;

  const build = () => {
    view?.destroy();
    view = new MergeView({
      a: { doc: props.before, extensions: readOnly(props.path, `${props.path} when the project started`) },
      b: { doc: props.after, extensions: readOnly(props.path, `${props.path} on the integration branch`) },
      parent: host,
      gutter: true,
      highlightChanges: true,
      collapseUnchanged: { margin: 3, minSize: 8 },
    });
  };

  onMount(build);
  createEffect(on(() => [props.path, props.before, props.after], build, { defer: true }));
  onCleanup(() => view?.destroy());

  return (
    <div class="diff-view" style={{ '--diff-max-h': props.maxHeight ?? '560px' }}>
      <div class="diff-view__heads" aria-hidden="true">
        <span>When the project started</span>
        <span>On the branch</span>
      </div>
      <div ref={host} class="diff-view__body" />
    </div>
  );
}
