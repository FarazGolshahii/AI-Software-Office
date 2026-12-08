import { For, Match, Show, Switch } from 'solid-js';
import type { PipelineStep } from '../../stores/selectors';

function Diamond(props: { filled: boolean }) {
  return (
    <svg width="12" height="12" viewBox="0 0 12 12" aria-hidden="true">
      <path
        d="M6 0.8 11.2 6 6 11.2 0.8 6z"
        fill={props.filled ? 'var(--decision)' : 'var(--surface)'}
        stroke="var(--decision)"
        stroke-width={props.filled ? 0 : 1.4}
      />
    </svg>
  );
}

/**
 * The phase strip above the floor (Main): done phases blue, the current one with a glow (grey
 * when the office is frozen), upcoming ones as empty rings, gates as violet diamonds. A gate
 * waiting for you is a button that opens it.
 */
export function PipelineStrip(props: {
  steps: readonly PipelineStep[];
  frozen?: boolean;
  onGate?: (taskId: string) => void;
}) {
  return (
    <nav aria-label="Project pipeline">
      <ol class="pipeline" data-frozen={props.frozen ? 'true' : 'false'}>
        <For each={props.steps}>
          {(s, i) => (
            <>
              <li style={{ display: 'contents' }}>
                <Switch>
                  <Match when={s.kind === 'gate'}>
                    <Show
                      when={s.waiting && props.onGate}
                      fallback={
                        <span
                          class="pipeline__gate"
                          role="img"
                          aria-label={s.status === 'done' ? `Approval gate passed: ${s.label}` : `Approval gate ahead: ${s.label}`}
                          title={s.label}
                        >
                          <Diamond filled={s.status === 'done'} />
                        </span>
                      }
                    >
                      <button
                        type="button"
                        class="pipeline__gate"
                        data-waiting="true"
                        aria-label={`${s.label} waits for you. Review the gate`}
                        title={`${s.label} · waiting for you`}
                        onClick={() => s.task && props.onGate?.(s.task.id)}
                      >
                        <Diamond filled={true} />
                      </button>
                    </Show>
                  </Match>
                  <Match when={s.kind === 'phase'}>
                    <span class="pipeline__step" data-status={s.status} aria-current={s.status === 'current' ? 'step' : undefined}>
                      <span class="pipeline__dot" aria-hidden="true" />
                      {s.label}
                      {s.status === 'current' && props.frozen ? ' · paused' : ''}
                      <span class="visually-hidden">{s.status === 'done' ? ', done' : s.status === 'todo' ? ', upcoming' : ', current phase'}</span>
                    </span>
                  </Match>
                </Switch>
              </li>
              <Show when={i() < props.steps.length - 1 && s.kind === 'phase' && props.steps[i() + 1]?.kind === 'phase'}>
                <span class="pipeline__line" aria-hidden="true" data-todo={props.steps[i() + 1]?.status === 'todo' ? 'true' : 'false'} />
              </Show>
            </>
          )}
        </For>
      </ol>
    </nav>
  );
}
