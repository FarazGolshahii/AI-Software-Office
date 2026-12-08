// Appendix D `warning` (~14:25, runaway branch): $4.12, "Soft cap 80%"; Sam's 80 % warning is
// in Activity and in Alerts.

import { openApp, settle } from '../support/app';
import { capture, officeAt } from '../support/screens';
import { test } from '../support/test';

const office = officeAt('warning');

test('office floor at the soft cap', async ({ page }) => {
  await openApp(page, office(), '/office', (p) => p.getByRole('heading', { name: 'Office floor' }));
  await capture(page, 'warning-office');
});

test("Sam's warning in Activity", async ({ page }) => {
  await openApp(page, office(), '/office', (p) => p.getByRole('heading', { name: 'Office floor' }));
  await page.getByRole('tab', { name: 'Activity' }).click();
  await settle(page);
  await capture(page, 'warning-activity');
});

test("Sam's warning in Alerts", async ({ page }) => {
  await openApp(page, office(), '/office?panel=alerts', (p) => p.getByRole('heading', { name: 'Alerts & approvals' }));
  await capture(page, 'warning-alerts', { fullPage: false });
});
