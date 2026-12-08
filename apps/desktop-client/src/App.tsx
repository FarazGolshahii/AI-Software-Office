import { HashRouter, Navigate, Route } from '@solidjs/router';
import { lazy } from 'solid-js';
import { Shell } from './components/shell/Shell';
import Office from './screens/office/Office';

// Routes (plan §1.1). Drawers and dialogs are query parameters on any page (see nav.ts).
const Home = lazy(() => import('./screens/Home'));
const Onboarding = lazy(() => import('./screens/onboarding/Onboarding'));
const Desk = lazy(() => import('./screens/desk/Desk'));
const ApprovalGate = lazy(() => import('./screens/gate/ApprovalGate'));
const Board = lazy(() => import('./screens/board/Board'));
const Team = lazy(() => import('./screens/team/Team'));
const Workflow = lazy(() => import('./screens/team/Workflow'));
const Library = lazy(() => import('./screens/library/Library'));
const Costs = lazy(() => import('./screens/costs/Costs'));
const Settings = lazy(() => import('./screens/settings/Settings'));
const Delivered = lazy(() => import('./screens/delivered/Delivered'));

// Dev-only screens: the design-system gallery and the Phase 0 spike probes.
const Foundations = lazy(() => import('./screens/dev/Foundations').then((m) => ({ default: m.Foundations })));
const DsGallery = lazy(() => import('./screens/dev/DsGallery'));
const PixiProbe = lazy(() => import('./screens/dev/PixiProbe'));
const TransportProbe = lazy(() => import('./screens/dev/TransportProbe'));

export default function App() {
  return (
    <HashRouter root={Shell}>
      <Route path="/" component={Home} />
      <Route path="/onboarding" component={Onboarding} />
      <Route path="/desk" component={Desk} />
      <Route path="/gate/:gateId" component={ApprovalGate} />
      <Route path="/office" component={Office} />
      <Route path="/board" component={Board} />
      <Route path="/team" component={Team} />
      <Route path="/team/workflow" component={Workflow} />
      <Route path="/library/:docId?" component={Library} />
      <Route path="/costs" component={Costs} />
      <Route path="/settings" component={Settings} />
      <Route path="/projects/:id/delivered" component={Delivered} />
      {import.meta.env.DEV ? (
        <>
          <Route path="/__ds" component={DsGallery} />
          <Route path="/__ds/foundations" component={Foundations} />
          <Route path="/dev/pixi" component={PixiProbe} />
          <Route path="/dev/transport" component={TransportProbe} />
        </>
      ) : null}
      <Route path="*" component={() => <Navigate href="/" />} />
    </HashRouter>
  );
}
