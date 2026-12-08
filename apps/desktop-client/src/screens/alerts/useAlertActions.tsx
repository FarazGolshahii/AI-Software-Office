import { useNavigate } from '@solidjs/router';
import { createSignal, Show, type JSX } from 'solid-js';
import { ROUTES, useOverlays } from '../../components/shell/nav';
import type { AlertActionRequest } from '../../components/product/AlertCard';
import { AgentPicker } from '../../components/product/AgentPicker';
import type { Alert, AlertAction } from '../../protocol';
import { office, request } from '../../stores/office';
import { agentName } from '../../stores/selectors';
import { toast, toastError } from '../../stores/ui';

type Payload = Record<string, unknown>;

function payloadOf(a: AlertAction): Payload {
  return a.payload && typeof a.payload === 'object' && !Array.isArray(a.payload) ? (a.payload as Payload) : {};
}

function str(v: unknown): string | null {
  return typeof v === 'string' && v ? v : null;
}

/**
 * What every alert button does (Alerts drawer, stage toast, Scrum advisories, briefing
 * recommendations). Returns the runner, a busy probe and a host for the reassign picker.
 */
export function useAlertActions(): {
  run: (req: AlertActionRequest) => Promise<void>;
  busy: (alertId: string) => string | null;
  Host: () => JSX.Element;
} {
  const overlays = useOverlays();
  const navigate = useNavigate();
  const [busy, setBusy] = createSignal<{ alertId: string; kind: string } | null>(null);
  const [picker, setPicker] = createSignal<{ anchor: HTMLElement; alert: Alert; taskId: string } | null>(null);

  const call = async (alert: Alert, kind: string, fn: () => Promise<unknown>, done?: string) => {
    setBusy({ alertId: alert.id, kind });
    try {
      await fn();
      if (done) toast(done);
    } catch (e) {
      toastError(e);
    } finally {
      setBusy(null);
    }
  };

  const run = async ({ alert, action, always, anchor }: AlertActionRequest) => {
    const p = payloadOf(action);
    const agentId = str(p.agent_id) ?? alert.agent_id;
    const taskId = str(p.task_id) ?? alert.task_id;
    const approvalId = str(p.approval_id) ?? alert.approval_id;
    switch (action.kind) {
      case 'TAP':
        if (agentId) overlays.tap(agentId);
        return;
      case 'ANSWER':
        if (agentId) overlays.tap(agentId, { mode: 'question', approval: approvalId ?? undefined });
        return;
      case 'HIRE_CLONE':
      case 'HIRE_HELP': {
        const role = str(p.role) ?? (agentId ? office.agents[agentId]?.role : null) ?? undefined;
        overlays.openDialog('hire', { step: '1', role, clone: action.kind === 'HIRE_CLONE' ? (agentId ?? undefined) : undefined });
        return;
      }
      case 'REASSIGN':
        if (taskId && anchor) setPicker({ anchor, alert, taskId });
        return;
      case 'ASSIGN': {
        const to = str(p.agent_id);
        if (taskId && to) {
          await call(alert, 'ASSIGN', () => request({ type: 'AssignTaskManually', task_id: taskId, agent_id: to }), `${office.tasks[taskId]?.key ?? 'The task'} went to ${agentName(office, to)}.`);
        } else if (taskId && anchor) {
          setPicker({ anchor, alert, taskId });
        }
        return;
      }
      case 'APPROVE':
        if (!approvalId) return;
        await call(
          alert,
          'APPROVE',
          () => request({ type: 'ResolveApproval', approval_id: approvalId, decision: always ? 'APPROVE_ALWAYS' : 'APPROVE_ONCE', text: null }),
          always ? 'Approved, and remembered for this role on this project.' : 'Approved once.',
        );
        return;
      case 'DENY':
        if (!approvalId) return;
        await call(alert, 'DENY', () => request({ type: 'ResolveApproval', approval_id: approvalId, decision: 'DENY', text: null }), 'Denied. The agent will find another way.');
        return;
      case 'RAISE_CAP':
        overlays.openDialog('cap');
        return;
      case 'OPEN_GATE':
        if (taskId) {
          overlays.closePanel();
          navigate(ROUTES.gate(taskId));
        }
        return;
      case 'OPEN_POLICY': {
        overlays.closePanel();
        navigate(str(p.route) ?? '/settings#policy');
        return;
      }
      case 'RESUME':
        if (agentId) {
          await call(alert, 'RESUME', () => request({ type: 'ResumeAgent', agent_id: agentId, directive: null, scope: 'TASK' }), `${agentName(office, agentId)} is back at work.`);
        } else {
          await call(alert, 'RESUME', () => request({ type: 'ResumeAll', project_id: office.project?.id ?? null }), 'The office is running again.');
        }
        return;
      case 'UNDO_TURN':
        if (agentId) await call(alert, 'UNDO_TURN', () => request({ type: 'UndoLastTurn', agent_id: agentId }), 'The last turn was undone.');
        return;
      case 'DISMISS':
        await call(alert, 'DISMISS', () =>
          request(
            { type: 'DismissAlert', alert_id: alert.id },
            {
              optimistic: (d) => {
                delete d.alerts[alert.id];
              },
            },
          ),
        );
        return;
      default: {
        // Unknown kinds carry a route when they lead somewhere.
        const route = str(p.route);
        if (route) {
          overlays.closePanel();
          navigate(route);
        }
      }
    }
  };

  const Host = () => (
    <Show when={picker()}>
      {(pk) => (
        <AgentPicker
          anchor={pk().anchor}
          label={`Reassign ${office.tasks[pk().taskId]?.key ?? 'the task'} to`}
          exclude={[office.tasks[pk().taskId]?.assigned_agent_id ?? '']}
          role={office.tasks[pk().taskId]?.assigned_role}
          onClose={() => setPicker(null)}
          onPick={(to) => {
            const { alert, taskId } = pk();
            setPicker(null);
            void call(alert, 'REASSIGN', () => request({ type: 'ReassignTask', task_id: taskId, agent_id: to.id }), `${office.tasks[taskId]?.key ?? 'The task'} went to ${to.name}.`);
          }}
        />
      )}
    </Show>
  );

  return { run, busy: (alertId) => (busy()?.alertId === alertId ? busy()!.kind : null), Host };
}
