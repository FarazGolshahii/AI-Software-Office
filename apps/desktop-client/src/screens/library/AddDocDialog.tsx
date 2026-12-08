// "Add a document" (Library; a gap in the artboards, plan §1.6): write a document or copy a
// file into the workspace and onto a shelf. Pinned documents ride along in every agent's
// context. Sends `AddDoc`; the daemon writes the file and records revision v1.

import { createMemo, createSignal, Show } from 'solid-js';
import { Button } from '../../components/ui/Button';
import { Field, TextArea, TextInput } from '../../components/ui/Field';
import { Dialog } from '../../components/ui/Overlay';
import { Segmented } from '../../components/ui/Selection';
import { canPickPaths, pickFiles } from '../../lib/native';
import type { WikiGroup } from '../../protocol';
import { office, request } from '../../stores/office';
import { toast, toastError } from '../../stores/ui';
import { defaultPath, docName, pathError } from './model';

type Source = 'write' | 'file';

const SHELF_HINT: Record<WikiGroup, string> = {
  PINNED: 'Every agent gets it with each task. Keep pinned docs short.',
  DESIGN: 'Agents read it when a task touches the design.',
  DECISIONS: 'Read when someone asks why something is the way it is.',
  OTHER: 'Read only when an agent looks for it.',
};

export default function AddDocDialog(props: { onClose: () => void; onAdded: (docId: string) => void }) {
  const [title, setTitle] = createSignal('');
  const [path, setPath] = createSignal('');
  const [pathTouched, setPathTouched] = createSignal(false);
  const [group, setGroup] = createSignal<WikiGroup>('PINNED');
  const [source, setSource] = createSignal<Source>('write');
  const [content, setContent] = createSignal('');
  const [file, setFile] = createSignal<string | null>(null);
  const [busy, setBusy] = createSignal(false);
  const [tried, setTried] = createSignal(false);

  // The path follows the title (or the picked file) until you edit it yourself.
  const shownPath = () => (pathTouched() ? path() : file() ? `docs/${docName(file()!)}` : defaultPath(title()));
  const pathErr = createMemo(() => pathError(shownPath()));
  const contentErr = createMemo(() => {
    if (source() === 'file') return file() ? null : 'Choose the file to copy.';
    return content().trim() ? null : 'Write the document, or copy a file instead.';
  });

  async function pick() {
    const [picked] = await pickFiles('Choose a document', ['md', 'markdown', 'txt', 'css', 'json', 'yaml', 'yml', 'svg']);
    if (picked) setFile(picked);
  }

  async function submit() {
    setTried(true);
    const p = office.project;
    if (!p || pathErr() || contentErr()) return;
    setBusy(true);
    try {
      const r = await request({
        type: 'AddDoc',
        project_id: p.id,
        path: shownPath().trim().replace(/\\/g, '/'),
        title: title().trim() || null,
        group: group(),
        content: source() === 'write' ? content() : null,
        source_path: source() === 'file' ? file() : null,
      });
      const id = r && r.kind === 'Created' ? r.id : null;
      toast({ text: `Added ${title().trim() || docName(shownPath())} to the library.`, tone: 'success' });
      if (id) props.onAdded(id);
      else props.onClose();
    } catch (e) {
      toastError(e, 'Could not add the document');
    } finally {
      setBusy(false);
    }
  }

  return (
    <Dialog
      title="Add a document"
      subtitle="It is saved in the workspace and shared with the team from the library shelf."
      size="confirm"
      onClose={props.onClose}
      bodyStyle={{ display: 'flex', 'flex-direction': 'column', gap: '14px' }}
      footer={
        <>
          <span class="grow" />
          <Button onClick={props.onClose}>Cancel</Button>
          <Button variant="primary" busy={busy()} onClick={() => void submit()}>
            Add to the library
          </Button>
        </>
      }
    >
      <div class="library-form-grid">
        <Field label="Title" hint="Optional. The file name is used when you leave it empty.">
          {(f) => (
            <TextInput id={f.id} aria-describedby={f.describedBy} value={title()} placeholder="Release checklist" onInput={(e) => setTitle(e.currentTarget.value)} />
          )}
        </Field>
        <Field label="Path in the workspace" error={tried() && pathErr()} hint="Where the file is written.">
          {(f) => (
            <TextInput
              id={f.id}
              mono
              aria-describedby={f.describedBy}
              invalid={f.invalid}
              value={shownPath()}
              onInput={(e) => {
                setPathTouched(true);
                setPath(e.currentTarget.value);
              }}
            />
          )}
        </Field>
      </div>

      <div class="field">
        <span id="add-shelf" class="field__label">
          Shelf
        </span>
        <Segmented<WikiGroup>
          label="Shelf"
          value={group()}
          onChange={setGroup}
          options={[
            { value: 'PINNED', label: 'Pinned for every agent' },
            { value: 'DESIGN', label: 'Design' },
            { value: 'DECISIONS', label: 'Decisions' },
            { value: 'OTHER', label: 'Other' },
          ]}
        />
        <span class="field__hint">{SHELF_HINT[group()]}</span>
      </div>

      <div class="field">
        <span class="field__label">Content</span>
        <Show when={canPickPaths()}>
          <Segmented<Source>
            label="Content"
            size="sm"
            value={source()}
            onChange={setSource}
            options={[
              { value: 'write', label: 'Write it here' },
              { value: 'file', label: 'Copy a file' },
            ]}
          />
        </Show>
        <Show
          when={source() === 'write'}
          fallback={
            <div class="row" style={{ gap: '10px', 'flex-wrap': 'wrap' }}>
              <Button size="sm" icon="folder" onClick={() => void pick()}>
                {file() ? 'Choose another file' : 'Choose a file…'}
              </Button>
              <span class="library-muted" style={{ 'font-family': 'var(--font-mono)', 'word-break': 'break-all' }}>
                {file() ?? 'No file chosen'}
              </span>
            </div>
          }
        >
          <TextArea
            mono
            rows={10}
            aria-label="Document content, in Markdown"
            invalid={tried() && !!contentErr()}
            value={content()}
            placeholder={'# Release checklist\n\n- Every route has a test\n- The changelog names each user story'}
            onInput={(e) => setContent(e.currentTarget.value)}
          />
        </Show>
        <Show when={tried() && contentErr()}>
          <span class="field__error" role="alert">
            {contentErr()}
          </span>
        </Show>
      </div>
    </Dialog>
  );
}
