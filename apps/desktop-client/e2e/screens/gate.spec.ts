// Appendix D `gate` (14:00): the blueprint gate waits for you ($0.61, "On hold", one alert);
// four deliverables, and Sam's pre-check has one "needs your call".

import { openApp, settle } from '../support/app';
import { capture, officeAt } from '../support/screens';
import { expect, test } from '../support/test';

const office = officeAt('gate');

test('office floor while the gate waits', async ({ page }) => {
  await openApp(page, office(), '/office', (p) => p.getByRole('heading', { name: 'Office floor' }));
  await capture(page, 'gate-office');
});

test('blueprint approval gate (Approval-Gate)', async ({ page }) => {
  await openApp(page, office(), '/office', (p) => p.getByRole('heading', { name: 'Office floor' }));
  await page.getByRole('button', { name: /Review the gate$/ }).click();
  await expect(page).toHaveURL(/#\/gate\//);
  await settle(page, page.getByRole('heading', { level: 1 }));
  await capture(page, 'gate-review');
});
