import { createEffect, createMemo, createSignal, For, on } from 'solid-js';
import { useOverlays } from '../../components/shell/nav';
import { AlertCard } from '../../components/product/AlertCard';
import { EmptyState } from '../../components/ui/Feedback';
import { UnderlineTabs } from '../../components/ui/Nav';
import { Drawer } from '../../components/ui/Overlay';
import { Icon } from '../../design/Icon';
import { office } from '../../stores/office';
import { alertNeedsYou, alertsInOrder } from '../../stores/selectors';
import { useAlertActions } from './useAlertActions';

type Filter = 'all' | 'needs' | 'security';

/** Alerts and approvals (Alerts artboard, plan P2.11): a 460 px drawer under the top bar. */
export default function AlertsDrawer() {
  const overlays = useOverlays();
  const actions = useAlertActions();
  const [filter, setFilter] = createSignal<Filter>('all');
  const all = createMemo(() => alertsInOrder(office));
  const needs = createMemo(() => all().filter(alertNeedsYou));
  const security = createMemo(() => all().filter((a) => a.severity === 'SECURITY'));
  const shown = () => (filter() === 'needs' ? needs() : filter() === 'security' ? security() : all());
  let body: HTMLDivElement | undefined;

  // `?alert=<id>` scrolls to that card (the stage toast and notifications link here).
  createEffect(
    on(
      () => overlays.params.alert,
      (id) => {
        if (!id) return;
        queueMicrotask(() => {
          const el = body?.querySelector<HTMLElement>(`[data-alert-id="${CSS.escape(id)}"]`);
          el?.scrollIntoView({ block: 'center' });
          el?.classList.add('alert-flash');
          setTimeout(() => el?.classList.remove('alert-flash'), 1400);
        });
      },
    ),
  );

  return (
    <>
      <Drawer
        label="Alerts and approvals"
        width="narrow"
        onClose={overlays.closePanel}
        bodyStyle={{ padding: '14px 16px 20px', gap: '12px' }}
        head={
          <div class="col" style={{ gap: '12px', width: '100%' }}>
            <div class="row" style={{ 'align-items': 'flex-start', gap: '12px' }}>
              <div class="grow">
                <h2 class="dialog__title" style={{ margin: 0, 'font-size': '20px', 'line-height': '26px' }}>
                  Alerts &amp; approvals
                </h2>
                <p style={{ margin: 0, 'font-size': '12.5px', color: 'var(--ink-muted)' }}>From Sam, the sandbox and the model router</p>
              </div>
              <button type="button" class="btn btn--plain btn--icon" aria-label="Close alerts" onClick={overlays.closePanel}>
                <Icon name="close" size={20} />
              </button>
            </div>
            <UnderlineTabs
              label="Filter alerts"
              idPrefix="alerts"
              dense
              value={filter()}
              onChange={setFilter}
              options={[
                { value: 'all', label: 'All', count: all().length },
                { value: 'needs', label: 'Needs you', count: needs().length },
                { value: 'security', label: 'Security', count: security().length },
              ]}
            />
          </div>
        }
      >
        <div ref={body} role="tabpanel" id={`alerts-panel-${filter()}`} aria-labelledby={`alerts-tab-${filter()}`} class="col" style={{ gap: '12px' }}>
          <For
            each={shown()}
            fallback={
              <EmptyState icon="alerts" title={filter() === 'security' ? 'No security blocks' : 'Nothing needs you'} style={{ 'margin-top': '24px' }}>
                {filter() === 'security'
                  ? 'The sandbox has not blocked anything on this project.'
                  : 'Sam will tell you here about loops, bottlenecks, installs and questions.'}
              </EmptyState>
            }
          >
            {(a) => (
              <div data-alert-id={a.id}>
                <AlertCard alert={a} data={office} busy={actions.busy(a.id)} onAction={(req) => void actions.run(req)} />
              </div>
            )}
          </For>
        </div>
      </Drawer>
      <actions.Host />
    </>
  );
}
