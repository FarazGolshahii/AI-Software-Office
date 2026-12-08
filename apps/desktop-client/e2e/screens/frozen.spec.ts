// Appendix D `frozen` (14:31, runaway branch): $5.00, "Paused", running off. Everyone is paused,
// 13 of 17 done, the budget-cap dialog is open and 4 tasks are on hold.

import { openApp } from '../support/app';
import { capture, officeAt } from '../support/screens';
import { test } from '../support/test';

const office = officeAt('frozen');

test('budget cap reached (Budget-Frozen)', async ({ page }) => {
  await openApp(page, office(), '/office?dialog=cap', (p) => p.getByRole('dialog'));
  await capture(page, 'frozen-cap', { fullPage: false });
});
