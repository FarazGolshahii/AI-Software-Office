import { createSignal, lazy, Match, onCleanup, Switch } from 'solid-js';
import { Foundations } from './screens/dev/Foundations';

// Spike probes (plan P0.3), loaded only on their dev routes so the main bundle is unchanged.
const PixiProbe = lazy(() => import('./screens/dev/PixiProbe'));
const TransportProbe = lazy(() => import('./screens/dev/TransportProbe'));

// Phase 0: the app shell (router, stores, overlays) arrives in plan step P2.3. Until then the
// window shows the design foundations gallery, the visual check for step P0.4.
export default function App() {
  const [hash, setHash] = createSignal(location.hash);
  const onHashChange = () => setHash(location.hash);
  window.addEventListener('hashchange', onHashChange);
  onCleanup(() => window.removeEventListener('hashchange', onHashChange));

  return (
    <Switch fallback={<Foundations />}>
      <Match when={hash().startsWith('#/dev/pixi')}>
        <PixiProbe />
      </Match>
      <Match when={hash().startsWith('#/dev/transport')}>
        <TransportProbe />
      </Match>
    </Switch>
  );
}
