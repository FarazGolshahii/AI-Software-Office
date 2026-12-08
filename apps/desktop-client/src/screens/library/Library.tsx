// Shared library (plan P2.19, Library artboard, document side): the shelves (pinned for every
// agent, design, decisions), a viewer with versions (`GetDoc`) and the pin toggle (`PinDoc`),
// and an aside with who read the document into context and its revisions. The code-index card
// waits for semantic search (P4.1).

import { useNavigate, useParams } from '@solidjs/router';
import { createEffect, createMemo, createResource, createSignal, For, on, Show } from 'solid-js';
import { AgentAvatar } from '../../components/product/Agent';
import { DocumentBody } from '../../components/product/Markdown';
import { WaitForOffice } from '../../components/shell/Wait';
import { hashHref, ROUTES } from '../../components/shell/nav';
import { Button } from '../../components/ui/Button';
import { EmptyState, Notice, Skeleton, Tag } from '../../components/ui/Feedback';
import { SearchInput } from '../../components/ui/Field';
import { Icon } from '../../design/Icon';
import { clock, dayClock, plural } from '../../lib/format';
import { canPickPaths, copyText, revealPath } from '../../lib/native';
import type { WikiDoc, WikiRevision } from '../../protocol';
import { now, office, query, request } from '../../stores/office';
import { toast, toastError } from '../../stores/ui';
import AddDocDialog from './AddDocDialog';
import { docMeta, docName, firstDoc, isDraft, libraryGroups, ownerName, statusTone } from './model';
import './library.css';

export default function Library() {
  return (
    <WaitForOffice needProject>
      <LibraryPage />
    </WaitForOffice>
  );
}

function LibraryPage() {
  const params = useParams<{ docId?: string }>();
  const navigate = useNavigate();
  const [filter, setFilter] = createSignal('');
  const [adding, setAdding] = createSignal(false);

  const docs = createMemo(() => Object.values(office.docs).filter((d) => d.project_id === office.project?.id));
  const groups = createMemo(() => libraryGroups(docs(), filter()));
  const selected = createMemo<WikiDoc | null>(() => {
    const id = params.docId;
    if (id && office.docs[id]) return office.docs[id];
    return firstDoc(libraryGroups(docs()));
  });

  return (
    <div class="page library">
      <div class="page__head">
        <div>
          <h1 class="page__title">Shared library</h1>
          <p class="page__sub">The bookshelf on the floor. Pinned docs ride along in every agent’s context; the code index answers everything else.</p>
        </div>
        <div class="page__actions">
          <SearchInput value={filter()} onInput={setFilter} label="Search documents" placeholder="Search documents" style={{ width: '280px', 'max-width': '100%' }} />
          <Button icon="upload" onClick={() => setAdding(true)}>
            Add a document
          </Button>
        </div>
      </div>

      <Show
        when={docs().length}
        fallback={
          <EmptyState
            icon="library"
            title="The library is empty"
            action={
              <Button variant="primary" icon="upload" onClick={() => setAdding(true)}>
                Add a document
              </Button>
            }
          >
            Documents appear here as the team writes them: the requirements, the architecture, API contracts and the decision log. Add your own to give every
            agent the same context.
          </EmptyState>
        }
      >
        <div class="library-layout">
          <nav class="library-shelves" aria-label="Documents">
            <For each={groups()} fallback={<p class="library-muted">No document matches “{filter()}”.</p>}>
              {(g) => (
                <section class="library-shelf" aria-labelledby={`shelf-${g.key}`}>
                  <h2 id={`shelf-${g.key}`} class="library-overline">
                    {g.label}
                  </h2>
                  <For each={g.docs}>
                    {(d) => (
                      <a href={hashHref(ROUTES.doc(d.id))} class="library-item" aria-current={selected()?.id === d.id ? 'page' : undefined}>
                        <span class="library-item__icon" aria-hidden="true">
                          <Icon name="document" size={16} />
                        </span>
                        <span class="library-item__text">
                          <span class="library-item__name">{docName(d.path)}</span>
                          <span class="library-item__meta">{docMeta(d, office.agents, now())}</span>
                        </span>
                        <Show when={isDraft(d)}>
                          <Tag tone="waiting" size="sm">
                            Draft
                          </Tag>
                        </Show>
                      </a>
                    )}
                  </For>
                </section>
              )}
            </For>
          </nav>

          <Show when={selected()} keyed fallback={<article class="library-viewer library-viewer--empty">Pick a document.</article>}>
            {(d) => <DocViewer doc={d} />}
          </Show>
        </div>
      </Show>

      <Show when={adding()}>
        <AddDocDialog
          onClose={() => setAdding(false)}
          onAdded={(id) => {
            setAdding(false);
            navigate(ROUTES.doc(id));
          }}
        />
      </Show>
    </div>
  );
}

function DocViewer(props: { doc: WikiDoc }) {
  // `keyed` above remounts the viewer per document; the live doc still updates in place.
  const live = () => office.docs[props.doc.id] ?? props.doc;
  const [rev, setRev] = createSignal<string | null>(null);
  const [pinning, setPinning] = createSignal(false);
  const wanted = () => rev() ?? live().current_rev;
  const [data, { refetch }] = createResource(
    () => ({ id: live().id, rev: wanted(), head: live().current_rev }),
    (k) => query({ type: 'GetDoc', doc_id: k.id, rev: k.rev }, 'Doc'),
  );
  // A new revision while you read the latest one: follow it.
  createEffect(
    on(
      () => live().current_rev,
      (head, prev) => {
        if (prev !== undefined && head !== prev && rev() === prev) setRev(null);
      },
    ),
  );
  const revisions = createMemo<WikiRevision[]>(() => [...(data.latest?.revisions ?? [])].sort((a, b) => b.created_at - a.created_at));
  const readers = createMemo(() => {
    const seen = new Set<string>();
    return office.docReads.filter((r) => r.docId === live().id && !seen.has(r.agentId) && seen.add(r.agentId)).slice(0, 8);
  });
  const workspaceFile = () => {
    const root = office.project?.workspace_path ?? '';
    const sep = root.includes('\\') ? '\\' : '/';
    return `${root.replace(/[\\/]+$/, '')}${sep}${live().path.replace(/[\\/]/g, sep)}`;
  };

  async function togglePin() {
    const pinned = !live().pinned;
    setPinning(true);
    try {
      await request({ type: 'PinDoc', doc_id: live().id, pinned });
      toast({
        text: pinned ? `${docName(live().path)} now rides along in every agent’s context.` : `${docName(live().path)} is no longer pinned. Agents read it only when they need it.`,
        tone: pinned ? 'success' : 'default',
        undo: () => void request({ type: 'PinDoc', doc_id: live().id, pinned: !pinned }).catch((e) => toastError(e, 'Could not undo')),
      });
    } catch (e) {
      toastError(e, 'Could not change the pin');
    } finally {
      setPinning(false);
    }
  }

  async function openInWorkspace() {
    if (canPickPaths()) {
      try {
        await revealPath(workspaceFile());
      } catch (e) {
        toastError(e, 'Could not open the workspace');
      }
      return;
    }
    const ok = await copyText(workspaceFile());
    toast(ok ? 'Copied the file’s path in the workspace.' : 'Could not copy the path.');
  }

  return (
    <>
      <article class="library-viewer" aria-labelledby="doc-title">
        <header class="library-viewer__head">
          <div class="library-viewer__title">
            <span class="library-viewer__path">{live().path}</span>
            <div class="row" style={{ gap: '8px', 'flex-wrap': 'wrap' }}>
              <h2 id="doc-title">{live().title}</h2>
              <Tag tone={statusTone(live().status_kind)}>{live().status_text}</Tag>
            </div>
          </div>
          <div class="library-viewer__actions">
            <label for="doc-ver" class="library-muted">
              Version
            </label>
            <select id="doc-ver" class="select library-select" value={wanted()} onChange={(e) => setRev(e.currentTarget.value === live().current_rev ? null : e.currentTarget.value)}>
              <Show when={revisions().length} fallback={<option value={live().current_rev}>{live().current_rev}</option>}>
                <For each={revisions()}>
                  {(r) => (
                    <option value={r.rev_label}>
                      {r.rev_label}
                      {r.rev_label === live().current_rev ? ' · current' : ''}
                    </option>
                  )}
                </For>
              </Show>
            </select>
            <button
              type="button"
              class="btn btn--secondary btn--sm library-pin"
              aria-pressed={live().pinned ? 'true' : 'false'}
              aria-busy={pinning() ? 'true' : undefined}
              disabled={pinning()}
              onClick={() => void togglePin()}
            >
              <Icon name="pin" size={16} />
              {live().pinned ? 'Pinned' : 'Pin for every agent'}
            </button>
            <Button size="sm" onClick={() => void openInWorkspace()}>
              {canPickPaths() ? 'Open in workspace' : 'Copy workspace path'}
            </Button>
          </div>
        </header>
        <Show when={rev() && rev() !== live().current_rev}>
          <div class="library-old">
            <Notice tone="info" title={`You are reading ${rev()}, not the current ${live().current_rev}.`} action={<Button size="sm" onClick={() => setRev(null)}>Show current</Button>} />
          </div>
        </Show>
        <div class="library-viewer__body">
          <Show
            when={!data.error}
            fallback={
              <Notice tone="error" title="This version did not load" action={<Button size="sm" onClick={() => void refetch()}>Try again</Button>}>
                {data.error instanceof Error ? data.error.message : String(data.error)}
              </Notice>
            }
          >
            <Show
              when={data.latest}
              fallback={
                <div class="col" style={{ gap: '10px' }}>
                  <Skeleton height="16px" width="70%" />
                  <Skeleton height="14px" />
                  <Skeleton height="14px" width="90%" />
                  <Skeleton height="14px" width="80%" />
                </div>
              }
            >
              {(r) => (
                <Show when={r().content.trim()} fallback={<p class="library-muted">This version is empty.</p>}>
                  <DocumentBody path={live().path} source={r().content} />
                </Show>
              )}
            </Show>
          </Show>
        </div>
      </article>

      <aside class="library-aside" aria-label="Document details">
        <section class="library-card" aria-labelledby="readers-h">
          <h2 id="readers-h" class="library-overline">
            Read into context
          </h2>
          <Show
            when={readers().length}
            fallback={<p class="library-muted">{live().pinned ? 'Pinned: every agent gets it with each task.' : 'Nobody has read it into context yet.'}</p>}
          >
            <For each={readers()}>
              {(r) => {
                const a = () => office.agents[r.agentId];
                return (
                  <div class="library-reader">
                    <Show when={a()} fallback={<span class="library-reader__gone" aria-hidden="true" />}>
                      {(ag) => <AgentAvatar name={ag().name} tint={ag().avatar_tint} size={26} />}
                    </Show>
                    <span class="library-reader__text">
                      <strong>{a()?.name ?? 'A former employee'}</strong>
                      <span>{r.reason}</span>
                    </span>
                    <span class="library-time">{dayClock(r.at, now())}</span>
                  </div>
                );
              }}
            </For>
          </Show>
        </section>

        <section class="library-card" aria-labelledby="revs-h">
          <h2 id="revs-h" class="library-overline">
            Revisions
          </h2>
          <Show when={revisions().length} fallback={<Skeleton height="36px" />}>
            <ol class="library-revs">
              <For each={revisions()}>
                {(r) => (
                  <li>
                    <button
                      type="button"
                      class="library-revs__ver"
                      aria-current={wanted() === r.rev_label ? 'true' : undefined}
                      onClick={() => setRev(r.rev_label === live().current_rev ? null : r.rev_label)}
                      title={`Read ${r.rev_label}`}
                    >
                      {r.rev_label}
                    </button>
                    <span class="library-revs__note">
                      {r.note || 'No note'}
                      {r.author_id ? ` · ${ownerName(r.author_id, office.agents)}` : ''} <span class="library-time">{clock(r.created_at)}</span>
                    </span>
                  </li>
                )}
              </For>
            </ol>
          </Show>
        </section>

        <section class="library-card" aria-labelledby="index-h">
          <div class="row" style={{ 'justify-content': 'space-between', gap: '8px' }}>
            <h2 id="index-h" class="library-overline">
              Code index
            </h2>
            <span class="library-index-state">
              <span aria-hidden="true" />
              Not built yet
            </span>
          </div>
          <p class="library-muted" style={{ margin: 0 }}>
            Semantic code search comes in a later version. Agents will then get the ten closest functions and classes instead of whole files. Today they read
            files through their tools, and {plural(docs().length, 'library document')} through this shelf.
          </p>
        </section>
      </aside>
    </>
  );

  function docs() {
    return Object.values(office.docs).filter((d) => d.project_id === office.project?.id);
  }
}
