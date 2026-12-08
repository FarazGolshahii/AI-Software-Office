// `/`: first run goes to setup, no live project goes to the desk, a delivered project opens its
// report and anything running opens the floor (plan P2.5, `homeTarget`).

import { Navigate } from '@solidjs/router';
import { WaitForOffice } from '../components/shell/Wait';
import { office } from '../stores/office';
import { homeTarget, isOnboarded } from './onboarding/setup';

export default function Home() {
  return (
    <WaitForOffice>
      <Navigate href={homeTarget(office, isOnboarded())} />
    </WaitForOffice>
  );
}
