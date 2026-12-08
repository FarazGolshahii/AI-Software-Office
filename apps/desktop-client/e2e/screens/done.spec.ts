// Appendix D `done` (14:34, happy branch): $2.85, "Complete", running off, "Delivered · 42 min";
// 17 of 17 done and the delivery report's KPIs: 31 min, 15 of 17 autonomous, $0.71 per story.

import { openApp, settle } from '../support/app';
import { capture, officeAt } from '../support/screens';
import { expect, test } from '../support/test';

const office = officeAt('done');

test('office floor, delivered', async ({ page }) => {
  await openApp(page, office(), '/office', (p) => p.getByRole('heading', { name: 'Office floor' }));
  await capture(page, 'done-office');
});

test('project delivered (Complete)', async ({ page }) => {
  await openApp(page, office(), '/desk', (p) => p.getByRole('heading', { name: 'Projects' }));
  // The project list's entry ("Delivered · $2.85"), not the top bar's ("Delivered · 42 min").
  await page.getByRole('link', { name: /Delivered · \$/ }).click();
  await expect(page).toHaveURL(/\/delivered/);
  await settle(page, page.getByRole('heading', { level: 1 }));
  await capture(page, 'done-delivered');
});
