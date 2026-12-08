import { useLocation, useNavigate, type RouteSectionProps } from '@solidjs/router';
import { createEffect, createMemo, createSignal, For, lazy, Match, on, onCleanup, onMount, Show, Suspense, Switch } from 'solid-js';
import { Icon } from '../../design/Icon';
import { inTauri } from '../../data/endpoint';
import { notify, reportOfficeState } from '../../lib/native';
import { cachedSettings, loadSettings } from '../../stores/catalog';
import { conn, discovery, hydrated, now, office, onEvents, retryConnection } from '../../stores/office';
import { agentName } from '../../stores/selectors';
import { applyTheme, dismissToast, holdToast, releaseToast, theme, toast, toasts } from '../../stores/ui';
import { Skeleton } from '../ui/Feedback';
import { ROUTES, useOverlays } from './nav';
import { TopBar } from './TopBar';
import './shell.css';

const InspectorDrawer = lazy(() => import('../../screens/office/InspectorDrawer'));
const TapDrawer = lazy(() => import('../../screens/office/TapDrawer'));
const AlertsDrawer = lazy(() => import('../../screens/alerts/AlertsDrawer'));
const BriefingDialog = lazy(() => import('../../screens/board/BriefingDialog'));
const HireWizard = lazy(() => import('../../screens/hire/HireWizard'));
const CapDialog = lazy(() => import('../../screens/costs/CapDialog'));
const LimitsDialog = lazy(() => import('../../screens/costs/LimitsDialog'));
const PricingDialog = lazy(() => import('../../screens/costs/PricingDialog'));

/** Pages without the top bar: first launch and the dev galleries. */
function isBare(path: string): boolean {
  return path.startsWith('/onboarding') || path.startsWith('/__ds') || path.startsWith('/dev/');
}

/**
 * The app frame: top bar, connection banner, the routed page, the URL-driven overlays and the
 * toaster. It also turns a few office events into prompts: the cap dialog when the budget
 * freezes, a toast when a gate waits, and desktop notifications while the window is hidden.
 */
export function Shell(props: RouteSectionProps) {
  const location = useLocation();
  const bare = () => isBare(location.pathname);
  let observer: ResizeObserver | undefined;

  const measure = (el: HTMLElement) => {
    observer?.disconnect();
    const set = () => document.documentElement.style.setProperty('--shell-top', `${el.getBoundingClientRect().height}px`);
    observer = new ResizeObserver(set);
    observer.observe(el);
    set();
  };
  createEffect(() => {
    if (bare()) document.documentElement.style.setProperty('--shell-top', '0px');
  });
  onCleanup(() => observer?.disconnect());

  // Theme follows the choice (system / day / night).
  createEffect(() => applyTheme(theme()));

  useOfficePrompts();
  useShellBridge();

  return (
    <div class="shell">
      <a class="skip-link" href="#main" onClick={(e) => (e.preventDefault(), document.getElementById('main')?.focus())}>
        Skip to content
      </a>
      <Show when={!bare()}>
        <TopBar ref={measure} />
      </Show>
      <ConnectionBanner />
      <main id="main" class="shell__main" tabindex="-1">
        <Suspense fallback={<PageSkeleton />}>{props.children}</Suspense>
      </main>
      <Show when={!bare()}>
        <OverlayHost />
      </Show>
      <Toaster />
    </div>
  );
}

function PageSkeleton() {
  return (
    <div class="page" aria-busy="true" aria-label="Loading">
      <Skeleton width="240px" height="30px" />
      <Skeleton width="420px" height="16px" />
      <Skeleton height="240px" />
    </div>
  );
}

/**
 * Drawers (`?panel=`) and dialogs (`?dialog=`) for whatever page is open. They wait for the
 * first full state: a link straight to one on a cold start (`?dialog=hire`) would otherwise
 * open it on an empty office, with no project to find a saved draft under and no team to
 * keep a new name clear of.
 */
function OverlayHost() {
  const o = useOverlays();
  return (
    <Show when={hydrated()}>
      <Suspense>
        <Switch>
          <Match when={o.panel() === 'inspect' && o.agent()}>
            <InspectorDrawer agentId={o.agent()!} />
          </Match>
          <Match when={o.panel() === 'tap' && o.agent()}>
            <TapDrawer agentId={o.agent()!} />
          </Match>
          <Match when={o.panel() === 'alerts'}>
            <AlertsDrawer />
          </Match>
        </Switch>
        <Switch>
          <Match when={o.dialog() === 'briefing'}>
            <BriefingDialog />
          </Match>
          <Match when={o.dialog() === 'hire'}>
            <HireWizard />
          </Match>
          <Match when={o.dialog() === 'cap'}>
            <CapDialog />
          </Match>
          <Match when={o.dialog() === 'limits'}>
            <LimitsDialog />
          </Match>
          <Match when={o.dialog() === 'pricing'}>
            <PricingDialog />
          </Match>
        </Switch>
      </Suspense>
    </Show>
  );
}

interface BannerView {
  tone: 'warning' | 'error' | 'info';
  title: string;
  text: string;
  retry: boolean;
}

/** "Daemon disconnected / reconnecting" (plan §1.6): an inline notice under the top bar. */
function ConnectionBanner() {
  const [everOpen, setEverOpen] = createSignal(false);
  createEffect(() => {
    if (conn().status === 'open') setEverOpen(true);
  });
  // Do not flash a banner during the first second of a cold start.
  const [grace, setGrace] = createSignal(true);
  onMount(() => {
    const t = setTimeout(() => setGrace(false), 1500);
    onCleanup(() => clearTimeout(t));
  });

  const view = createMemo<BannerView | null>(() => {
    const c = conn();
    const d = discovery();
    // A final answer from discovery ("you stopped the service") beats "reconnecting".
    if (c.status !== 'open' && d.error && !d.transient) {
      return { tone: 'error', title: 'The office service is not running.', text: d.error, retry: true };
    }
    switch (c.status) {
      case 'open':
        return null;
      case 'mismatch':
        return {
          tone: 'error',
          title: 'Version mismatch.',
          text: 'This window and the office service speak different protocol versions. Quit AI Office completely and open it again to update both.',
          retry: false,
        };
      case 'unauthorized':
        return { tone: 'warning', title: 'Reconnecting.', text: 'The office service changed its access key. Fetching the new one…', retry: true };
      case 'reconnecting': {
        const secs = c.retryAt ? Math.max(0, Math.ceil((c.retryAt - now()) / 1000)) : 0;
        return {
          tone: c.attempt >= 4 ? 'error' : 'warning',
          title: 'Lost the connection to the office service.',
          text: `${secs > 0 ? `Trying again in ${secs} s` : 'Trying again now'} (attempt ${c.attempt}). Your agents keep working in the background; nothing is lost.`,
          retry: true,
        };
      }
      default:
        break;
    }
    if (d.error) {
      return {
        tone: d.transient ? 'warning' : 'error',
        title: d.transient ? 'Starting the office service…' : 'The office service is not running.',
        text: d.error,
        retry: true,
      };
    }
    if (grace()) return null;
    if (everOpen()) return { tone: 'warning', title: 'Reconnecting…', text: 'Waiting for the office service to answer.', retry: true };
    return { tone: 'info', title: 'Connecting to the office service…', text: 'This takes a moment on a cold start.', retry: false };
  });

  return (
    <Show when={view()}>
      {(v) => (
        <div class="conn-banner" data-tone={v().tone} role={v().tone === 'error' ? 'alert' : 'status'}>
          <Icon name={v().tone === 'error' ? 'warning' : 'info'} size={16} />
          <span class="conn-banner__text">
            <strong>{v().title}</strong> {v().text}
          </span>
          <Show when={v().retry}>
            <button type="button" class="btn btn--secondary btn--sm" onClick={() => retryConnection()}>
              Retry now
            </button>
          </Show>
        </div>
      )}
    </Show>
  );
}

function Toaster() {
  return (
    <div class="toaster" role="status" aria-live="polite" aria-relevant="additions">
      <For each={toasts}>
        {(t) => (
          <div
            class="toast"
            data-tone={t.tone}
            onMouseEnter={() => holdToast(t.id)}
            onMouseLeave={() => releaseToast(t.id)}
            onFocusIn={() => holdToast(t.id)}
            onFocusOut={() => releaseToast(t.id)}
          >
            <Show when={t.tone === 'error'}>
              <span aria-hidden="true" style={{ color: '#FF8A8A', display: 'inline-flex' }}>
                <Icon name="warning" size={16} />
              </span>
            </Show>
            <span class="toast__text">{t.text}</span>
            <Show when={t.action}>
              {(a) => (
                <button
                  type="button"
                  onClick={() => {
                    a().run();
                    dismissToast(t.id);
                  }}
                >
                  {a().label}
                </button>
              )}
            </Show>
            <button type="button" class="toast__close" aria-label="Dismiss" onClick={() => dismissToast(t.id)}>
              <Icon name="close" size={16} />
            </button>
          </div>
        )}
      </For>
    </div>
  );
}

/** Office events that deserve a prompt wherever you are in the app. */
/**
 * Keeps the desktop shell in step (src-tauri `report_office_state`): the tray's Pause / Resume
 * label, whether closing the window pauses the office (Settings "Keep working after I close
 * the window"), and the canvas colour the next window paints first.
 */
function useShellBridge() {
  if (!inTauri()) return;
  createEffect(
    on(hydrated, (ready) => {
      if (ready) void loadSettings().catch(() => undefined);
    }),
  );
  createEffect(() => {
    const keepWorking = cachedSettings()?.settings.keep_working_on_close ?? true;
    void reportOfficeState({ running: office.running, keepWorking, night: theme() === 'night' });
  });
}

function useOfficePrompts() {
  const navigate = useNavigate();
  const overlays = useOverlays();
  const location = useLocation();

  // The budget cap: open the cap dialog once per freeze.
  createEffect(
    on(
      () => (hydrated() ? office.budget?.state : undefined),
      (state, prev) => {
        if (state === 'FROZEN' && prev !== undefined && prev !== 'FROZEN' && overlays.dialog() !== 'cap') {
          if (!isBare(location.pathname)) overlays.openDialog('cap');
          void notify('Budget cap reached', 'Every agent is paused. Raise the cap or wrap up the project.');
        }
      },
    ),
  );

  const off = onEvents((envelopes) => {
    for (const env of envelopes) {
      const e = env.event;
      if (env.seq === 0) continue;
      switch (e.type) {
        case 'ApprovalRequested': {
          const a = e.approval;
          if ((a.kind === 'GATE' || a.kind === 'ROUTE_GATE') && a.task_id) {
            const task = office.tasks[a.task_id];
            const title = task?.title ?? 'A gate';
            toast({
              text: `${title} is waiting for your sign-off.`,
              action: { label: 'Review', run: () => navigate(ROUTES.gate(a.task_id!)) },
              duration: 10000,
            });
            void notify('Waiting for your sign-off', title);
          } else if (a.kind === 'QUESTION' && a.agent_id) {
            // An agent asks you something (Nora "asks you questions"): answer in the tap drawer.
            const who = agentName(office, a.agent_id);
            toast({
              text: `${who} has a question for you.`,
              action: { label: 'Answer', run: () => overlays.tap(a.agent_id!, { mode: 'question', approval: a.id }) },
              duration: 0,
            });
            void notify(`${who} has a question`, 'Open AI Office to answer.');
          }
          break;
        }
        case 'ScrumAlert': {
          const a = e.alert;
          if (a.status === 'OPEN' && (a.severity === 'CRITICAL' || a.severity === 'NEEDS_YOU' || a.severity === 'SECURITY')) {
            void notify(a.title, a.message);
          }
          break;
        }
        case 'ProjectUpdated': {
          const p = e.project;
          if (p.status === 'COMPLETED' && p.id === office.project?.id) {
            toast({
              text: `${p.name} is delivered.`,
              tone: 'success',
              action: { label: 'See the report', run: () => navigate(ROUTES.delivered(p.id)) },
              duration: 0,
            });
            void notify('Project delivered', p.name);
          }
          break;
        }
        default:
          break;
      }
    }
  });
  onCleanup(off);
}

