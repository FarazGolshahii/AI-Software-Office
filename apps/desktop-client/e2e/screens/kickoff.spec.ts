// Appendix D `kickoff` (13:51, before the start): the project is a draft, seven agents sit idle
// at their desks, open desks are dashed and the board is empty.

import { openApp } from '../support/app';
import { capture, officeAt } from '../support/screens';
import { test } from '../support/test';

const office = officeAt('kickoff');

test('your desk: the new project brief (Kickoff)', async ({ page }) => {
  await openApp(page, office(), '/desk', (p) => p.getByRole('heading', { name: 'What should the office build?' }));
  // The workspace is the scratch office's temporary folder: a new name, under your user folder.
  await capture(page, 'kickoff-desk', { mask: [page.locator('.desk-folder__path')] });
});

test('office floor before the start', async ({ page }) => {
  await openApp(page, office(), '/office', (p) => p.getByRole('heading', { name: 'Office floor' }));
  await capture(page, 'kickoff-office');
});
