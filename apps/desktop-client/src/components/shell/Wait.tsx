import { A } from '@solidjs/router';
import { Show, type JSX } from 'solid-js';
import { conn, discovery, hydrated, office } from '../../stores/office';
import { EmptyState, Skeleton } from '../ui/Feedback';

/** Shown until the first full state arrives (cold start, or the service still starting). */
export function PageWait(props: { label?: string }) {
  const text = () => {
    if (props.label) return props.label;
    if (discovery().error) return 'Waiting for the office service…';
    if (conn().status === 'reconnecting') return 'Reconnecting to the office service…';
    return 'Opening the office…';
  };
  return (
    <div class="page-wait" aria-busy="true">
      <span class="spin" aria-hidden="true" style={{ width: '20px', height: '20px', 'border-width': '2.5px' }} />
      <span>{text()}</span>
      <div class="col" style={{ gap: '8px', width: 'min(520px, 100%)', 'margin-top': '8px' }}>
        <Skeleton height="14px" />
        <Skeleton height="14px" width="80%" />
        <Skeleton height="14px" width="60%" />
      </div>
    </div>
  );
}

/** Renders the page once the office is loaded; optionally only when a project is open. */
export function WaitForOffice(props: { children: JSX.Element; needProject?: boolean; noProject?: JSX.Element }) {
  return (
    <Show when={hydrated()} fallback={<PageWait />}>
      <Show when={!props.needProject || office.project} fallback={props.noProject ?? <NoProject />}>
        {props.children}
      </Show>
    </Show>
  );
}

export function NoProject() {
  return (
    <div class="page">
      <EmptyState
        icon="folder"
        title="No project is open"
        action={
          <A href="/desk" class="btn btn--primary">
            Go to your desk
          </A>
        }
      >
        Start a project at your desk, or open one you worked on before.
      </EmptyState>
    </div>
  );
}
