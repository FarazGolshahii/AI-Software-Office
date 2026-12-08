// First launch (Onboarding artboard, plan P2.5): an empty office, before any provider, workspace
// or team. Each of the four steps, reached from the step list on the left.

import { openApp, settle } from '../support/app';
import { capture, officeAt } from '../support/screens';
import { test } from '../support/test';

const office = officeAt(null);

const STEPS = [
  ['1-provider', 'Connect a model', 'Connect a model provider'],
  ['2-workspace', 'Choose a workspace', 'Choose a workspace folder'],
  ['3-team', 'Seat your team', 'Seat your team'],
  ['4-safety', 'Safety and limits', 'Safety and limits'],
] as const;

test('onboarding, every step', async ({ page }) => {
  await openApp(page, office(), '/onboarding', (p) => p.getByRole('heading', { name: 'Set up your office' }));
  for (const [name, step, heading] of STEPS) {
    await test.step(step, async () => {
      await page.getByRole('button', { name: new RegExp(`^\\d?\\s*${step}`) }).click();
      await settle(page, page.getByRole('heading', { name: heading, exact: true }));
      await capture(page, `onboarding-${name}`);
    });
  }
});
