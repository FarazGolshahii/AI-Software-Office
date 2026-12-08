import { useNavigate } from '@solidjs/router';
import { createMemo, For, Show } from 'solid-js';
import { ROUTES, useOverlays } from '../../components/shell/nav';
import { WaitForOffice } from '../../components/shell/Wait';
import { PipelineStrip } from '../../components/product/Pipeline';
import { EmptyState } from '../../components/ui/Feedback';
import { Icon } from '../../design/Icon';
import type { Alert, Hotspot } from '../../protocol';
import { now, office } from '../../stores/office';
import { agentName, floorStatusLine, officeFrozen, pipeline, topAlert } from '../../stores/selectors';
import { setThemeChoice, theme } from '../../stores/ui';
import { selectAgent, zoom, zoomBy, ZOOM_STEPS } from '../../stores/view';
import { FloorStage } from './FloorStage';
import { inspectedAgent, SidePanel } from './SidePanel';
import './office.css';

const LEGEND = [
  { label: 'Idle', color: '#2E9B55' },
  { label: 'Working', color: '#E3A008' },
  { label: 'Waiting', color: '#EE6A1F' },
  { label: 'Needs you', color: '#D63030' },
  { label: 'Paused', color: '#8B9099' },
];

/** The office floor (Main / Main-Night artboards, plan P2.8). */
export default function Office() {
  return (
    <WaitForOffice needProject>
      <OfficeFloor />
    </WaitForOffice>
  );
}

function OfficeFloor() {
  const navigate = useNavigate();
  const overlays = useOverlays();
  const steps = createMemo(() => pipeline(office));
  const frozen = () => officeFrozen(office);
  const alert = createMemo(() => topAlert(office));

  const onHotspot = (h: Hotspot) => {
    if (h.kind === 'HIRE') overlays.openDialog('hire', { step: '1' });
    else navigate(h.route || '/office');
  };

  return (
    <div class="office">
      <section class="office__main" aria-labelledby="office-title">
        <header class="office__head">
          <div style={{ 'min-width': 0 }}>
            <h1 id="office-title" class="page__title">
              Office floor
            </h1>
            <p class="office__status" aria-live="polite">
              {floorStatusLine(office, now())}
            </p>
          </div>
          <PipelineStrip steps={steps()} frozen={frozen()} onGate={(taskId) => navigate(ROUTES.gate(taskId))} />
        </header>

        <section class="stage" aria-label="Office floor">
          <Show
            when={Object.keys(office.agents).length > 0}
            fallback={
              <EmptyState icon="hire" title="The floor is empty" action={<button type="button" class="btn btn--primary" onClick={() => overlays.openDialog('hire', { step: '1' })}>Hire agent</button>}>
                Hire your first agent, or seat a team from your desk.
              </EmptyState>
            }
          >
            <div class="stage__zoom" style={{ transform: `scale(${zoom()})` }}>
              <FloorStage
                data={office}
                night={theme() === 'night'}
                now={now()}
                zoom={zoom()}
                selectedId={inspectedAgent()?.id ?? null}
                onPick={(id) => selectAgent(id)}
                onHire={(slot) => overlays.openDialog('hire', { step: '1', slot })}
                onHotspot={onHotspot}
              />
            </div>
          </Show>

          <div class="stage__hud">
            <div class="hud-group" role="group" aria-label="Office lighting">
              <button type="button" aria-pressed={theme() === 'day'} aria-label="Day lighting" title="Day lighting" onClick={() => setThemeChoice('day')}>
                <svg width="16" height="16" viewBox="0 0 24 24" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round">
                  <path d="M12 3.5V2M12 22v-1.5M3.5 12H2M22 12h-1.5M6 6 4.9 4.9M19.1 19.1 18 18M6 18l-1.1 1.1M19.1 4.9 18 6M8 12a4 4 0 1 0 8 0a4 4 0 1 0-8 0" />
                </svg>
              </button>
              <button type="button" aria-pressed={theme() === 'night'} aria-label="Night lighting" title="Night lighting" onClick={() => setThemeChoice('night')}>
                <svg width="16" height="16" viewBox="0 0 24 24" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round">
                  <path d="M20 14.5A8 8 0 0 1 9.5 4a8 8 0 1 0 10.5 10.5z" />
                </svg>
              </button>
            </div>
            <div class="hud-group" role="group" aria-label="Zoom">
              <button
                type="button"
                aria-label="Zoom out"
                title="Zoom out"
                aria-disabled={zoom() <= ZOOM_STEPS[0] ? 'true' : 'false'}
                onClick={() => zoomBy(-1)}
              >
                <svg width="16" height="16" viewBox="0 0 24 24" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round">
                  <path d="M10.5 17a6.5 6.5 0 1 0 0-13a6.5 6.5 0 0 0 0 13zM20 20l-4.6-4.6M7.5 10.5h6" />
                </svg>
              </button>
              <button
                type="button"
                aria-label="Zoom in"
                title="Zoom in"
                aria-disabled={zoom() >= ZOOM_STEPS[ZOOM_STEPS.length - 1] ? 'true' : 'false'}
                onClick={() => zoomBy(1)}
              >
                <Icon name="zoom-in" size={16} />
              </button>
            </div>
          </div>

          <Show when={alert()}>{(a) => <StageAlert alert={a()} onOpen={() => overlays.openPanel('alerts', { alert: a().id })} />}</Show>
        </section>

        <div class="legend" role="group" aria-label="Status legend">
          <For each={LEGEND}>
            {(l) => (
              <span>
                <i aria-hidden="true" style={{ background: l.color }} />
                {l.label}
              </span>
            )}
          </For>
        </div>
      </section>

      <SidePanel />
    </div>
  );
}

/** The alert toast at the bottom left of the stage (Main artboard). */
function StageAlert(props: { alert: Alert; onOpen: () => void }) {
  const a = () => props.alert;
  const tone = () => (a().severity === 'NEEDS_YOU' ? 'decision' : a().severity === 'WARNING' ? 'warning' : 'error');
  const sub = () => {
    const who = a().agent_id ? agentName(office, a().agent_id) : null;
    const task = a().task_id ? office.tasks[a().task_id!] : undefined;
    return [who, task?.key, a().message].filter(Boolean).join(' · ');
  };
  const cta = () => (a().severity === 'NEEDS_YOU' ? 'Decide' : 'Review');
  // Named by what it shows (WCAG 2.5.3); the hidden end says where "Review" goes.
  return (
    <button type="button" class="stage__alert" data-tone={tone()} onClick={props.onOpen}>
      <span class="stage__alert-icon" aria-hidden="true">
        <Icon name={tone() === 'decision' ? 'info' : tone() === 'warning' ? 'bottleneck' : 'warning'} size={16} />
      </span>
      <span class="stage__alert-text">
        <span class="stage__alert-title">{a().title}</span>
        <span class="stage__alert-sub">{sub()}</span>
      </span>
      <span class="stage__alert-cta">
        {cta()}
        <span class="visually-hidden"> in alerts and approvals</span>
      </span>
    </button>
  );
}
