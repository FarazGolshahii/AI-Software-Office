// The foundations page (`/__ds/foundations`, plan P2.4): colour, status, type and icons as the
// app renders them, in both themes, against the DS-Color, DS-States, DS-Type and DS-Icons boards.

import { frames } from '../support/app';
import { checkA11y } from '../support/axe';
import { expect, test } from '../support/test';

const SECTIONS = ['color', 'status', 'type', 'icons'] as const;

for (const theme of ['day', 'night'] as const) {
  test(`foundations, ${theme}`, async ({ page }) => {
    await page.goto('/#/__ds/foundations');
    await page
      .getByRole('group', { name: 'Theme' })
      .getByRole('button', { name: theme === 'day' ? 'Day' : 'Night' })
      .click();
    await expect(page.locator('html')).toHaveAttribute('data-theme', theme);
    await page.waitForFunction(() => document.fonts.status === 'loaded');
    await frames(page);
    for (const id of SECTIONS) {
      await test.step(id, async () => {
        await expect(page.locator(`section[aria-labelledby="fd-${id}"]`)).toHaveScreenshot(`${id}-${theme}.png`);
      });
    }
    await checkA11y(page, { name: theme });
  });
}
