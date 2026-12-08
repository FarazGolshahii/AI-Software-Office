// Appendix D `tap` (14:11): Kai is paused for your directive (Waiting); the rest keep working.

import { openApp, settle } from '../support/app';
import { capture, officeAt } from '../support/screens';
import { expect, test } from '../support/test';

const office = officeAt('tap');

test('tap on the shoulder, Kai waiting (Tap-Shoulder)', async ({ page }) => {
  await openApp(page, office(), '/office', (p) => p.getByRole('heading', { name: 'Office floor' }));
  // Kai's name tag picks him in the side panel, which asks for the directive he waits on.
  await page.getByRole('button', { name: /^Kai.*, Frontend, / }).click();
  await page.getByRole('button', { name: 'Write the directive' }).click();
  await expect(page).toHaveURL(/panel=tap&agent=/);
  await settle(page, page.getByRole('dialog'));
  await capture(page, 'tap', { fullPage: false });
});
