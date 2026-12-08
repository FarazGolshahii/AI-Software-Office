import { createMemo, For, Show } from 'solid-js';
import type { Agent } from '../../protocol';
import { now, office } from '../../stores/office';
import { agentActivity, agentsInOrder, isScrumMaster, shortRole, stateLabel, visibleState } from '../../stores/selectors';
import { Popover } from '../ui/Overlay';
import { AgentAvatar } from './Agent';

const ORDER = { idle: 0, waiting: 1, working: 2, error: 3, paused: 4 } as const;

/**
 * Reassign picker (plan §1.6 gap): a popover with the team, idle people first. People of the
 * same role as the task are listed before the rest.
 */
export function AgentPicker(props: {
  anchor: HTMLElement;
  label: string;
  /** Agents that cannot take the work (the current holder). */
  exclude?: readonly string[];
  /** Role the work was written for; matching people come first. */
  role?: string | null;
  onPick: (agent: Agent) => void;
  onClose: () => void;
}) {
  const people = createMemo(() =>
    agentsInOrder(office)
      .filter((a) => !isScrumMaster(a) && !(props.exclude ?? []).includes(a.id) && !(a.state === 'FROZEN' && a.frozen_reason === 'BENCHED'))
      .sort((a, b) => {
        const ra = props.role && a.role === props.role ? 0 : 1;
        const rb = props.role && b.role === props.role ? 0 : 1;
        return ra - rb || ORDER[visibleState(a)] - ORDER[visibleState(b)];
      }),
  );
  return (
    <Popover anchor={props.anchor} onClose={props.onClose} label={props.label} width={320} placement="top-start">
      <span class="menu-label">{props.label}</span>
      <Show when={people().length} fallback={<span class="menu-label" style={{ 'text-transform': 'none', 'letter-spacing': 0 }}>Nobody else can take this right now.</span>}>
        <For each={people()}>
          {(a) => (
            <button type="button" class="menu-item" style={{ height: 'auto', padding: '8px 10px', gap: '10px' }} onClick={() => props.onPick(a)}>
              <AgentAvatar name={a.name} tint={a.avatar_tint} state={visibleState(a)} size={28} />
              <span class="col grow" style={{ gap: '1px', 'min-width': 0, 'text-align': 'left' }}>
                <span style={{ 'font-weight': 600, 'font-size': '13px' }}>
                  {a.name} <span style={{ 'font-weight': 400, color: 'var(--ink-muted)' }}>{shortRole(a)}</span>
                </span>
                <span class="ellipsis" style={{ 'font-size': '12px', color: 'var(--ink-secondary)' }}>
                  {stateLabel(visibleState(a))} · {agentActivity(office, a, now())}
                </span>
              </span>
            </button>
          )}
        </For>
      </Show>
    </Popover>
  );
}
