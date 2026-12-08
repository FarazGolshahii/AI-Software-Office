import { A, useLocation } from '@solidjs/router';
import { createMemo, createSignal, For, Show } from 'solid-js';
import { Icon } from '../../design/Icon';
import { now, office, request } from '../../stores/office';
import { budgetGauge, needsYouCount, officeFrozen, projectSub } from '../../stores/selectors';
import { toast, toastError } from '../../stores/ui';
import { BudgetGauge } from '../product/Money';
import { LogoMark } from './LogoMark';
import { hashHref, useOverlays } from './nav';

const TABS = [
  { key: 'office', label: 'Office', href: '/office' },
  { key: 'board', label: 'Board', href: '/board' },
  { key: 'library', label: 'Library', href: '/library' },
  { key: 'costs', label: 'Costs', href: '/costs' },
  { key: 'team', label: 'Team', href: '/team' },
] as const;

/** Which tab a path belongs to (the workflow graph lives under Team, the gate under Office). */
export function activeTab(path: string): string | null {
  if (path.startsWith('/office') || path.startsWith('/gate')) return 'office';
  if (path.startsWith('/board')) return 'board';
  if (path.startsWith('/library')) return 'library';
  if (path.startsWith('/costs')) return 'costs';
  if (path.startsWith('/team')) return 'team';
  return null;
}

/**
 * The top bar (TopBar artboard): logo, project switcher, five tabs, run toggle, the 212 px
 * budget gauge, the alerts bell with its "needs you" count, "Ask Scrum Master", "Hire agent"
 * and Settings. It wraps onto two rows when the window is narrow.
 */
export function TopBar(props: { ref?: (el: HTMLElement) => void }) {
  const location = useLocation();
  const overlays = useOverlays();
  const tab = () => activeTab(location.pathname);
  const gauge = createMemo(() => budgetGauge(office));
  const alerts = () => needsYouCount(office);
  const hasProject = () => !!office.project && office.project.status !== 'ARCHIVED';
  const live = () => hasProject() && office.project!.status !== 'DRAFT' && office.project!.status !== 'COMPLETED';
  const running = () => office.running && !officeFrozen(office);
  const [busy, setBusy] = createSignal(false);

  const toggleRun = async () => {
    if (!office.project || busy()) return;
    setBusy(true);
    const pausing = running();
    try {
      await request(pausing ? { type: 'PauseAll', project_id: office.project.id } : { type: 'ResumeAll', project_id: office.project.id });
      toast(pausing ? 'Everyone is paused. Work in flight is saved.' : 'The office is running again.');
    } catch (e) {
      toastError(e, pausing ? 'Could not pause' : 'Could not resume');
    } finally {
      setBusy(false);
    }
  };

  return (
    <header class="topbar" ref={(el) => props.ref?.(el)}>
      <div class="topbar__brand">
        <A href="/office" class="topbar__logo" aria-label="AI Office — back to the floor">
          <LogoMark size={28} />
          <span class="topbar__name">AI Office</span>
        </A>
        <span aria-hidden="true" class="topbar__sep" />
        <A href="/desk" class="topbar__project">
          <span class="topbar__project-text">
            <span class="topbar__project-name">{office.project?.name ?? 'Your desk'}</span>
            <span class="topbar__project-sub">{projectSub(office, now())}</span>
          </span>
          <span class="visually-hidden">. Switch project or start a new one</span>
          <svg width="14" height="14" viewBox="0 0 24 24" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
            <path d="M6 9l6 6 6-6" />
          </svg>
        </A>
      </div>

      <nav aria-label="Primary" class="topbar__nav">
        <For each={TABS}>
          {(t) => (
            <a href={hashHref(t.href)} class="topbar__tab" aria-current={tab() === t.key ? 'page' : undefined}>
              {t.label}
            </a>
          )}
        </For>
      </nav>

      <div aria-hidden="true" class="topbar__spacer" />

      <div class="topbar__actions">
        <Show when={live()}>
          <button
            type="button"
            class="topbar__icon"
            aria-label={running() ? 'Pause all agents' : 'Resume all agents'}
            title={running() ? 'Pause all agents' : 'Resume all agents'}
            disabled={busy() || office.budget?.state === 'FROZEN'}
            onClick={toggleRun}
          >
            <Show
              when={running()}
              fallback={
                <svg width="16" height="16" viewBox="0 0 24 24" aria-hidden="true" fill="currentColor" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round">
                  <path d="M8 5.5v13l10.5-6.5z" />
                </svg>
              }
            >
              <svg width="16" height="16" viewBox="0 0 24 24" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round">
                <path d="M9 6v12M15 6v12" />
              </svg>
            </Show>
          </button>
        </Show>

        <BudgetGauge
          gauge={gauge()}
          href="#/costs"
          onClick={(e) => {
            if (office.budget?.state === 'FROZEN') {
              e.preventDefault();
              overlays.openDialog('cap');
            }
          }}
        />

        <button
          type="button"
          class="topbar__icon"
          aria-label={`Alerts, ${alerts()} need you`}
          title="Alerts and approvals"
          aria-expanded={overlays.panel() === 'alerts'}
          onClick={() => (overlays.panel() === 'alerts' ? overlays.closePanel() : overlays.openPanel('alerts'))}
        >
          <Icon name="alerts" size={16} />
          <Show when={alerts() > 0}>
            <span class="topbar__badge" aria-hidden="true">
              {alerts() > 99 ? '99+' : alerts()}
            </span>
          </Show>
        </button>

        <Show when={hasProject()}>
          <button type="button" class="topbar__btn" onClick={() => overlays.openDialog('briefing')}>
            <Icon name="ask" size={16} />
            <span class="topbar__btn-label">Ask Scrum Master</span>
          </button>
          <button type="button" class="topbar__btn topbar__btn--primary" onClick={() => overlays.openDialog('hire', { step: '1' })}>
            <Icon name="hire" size={16} />
            <span class="topbar__btn-label">Hire agent</span>
          </button>
        </Show>

        <A href="/settings" class="topbar__icon" aria-label="Settings" title="Settings" aria-current={location.pathname.startsWith('/settings') ? 'page' : undefined}>
          <Icon name="settings" size={16} />
        </A>
      </div>
    </header>
  );
}
