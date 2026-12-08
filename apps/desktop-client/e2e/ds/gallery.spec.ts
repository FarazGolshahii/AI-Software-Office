// The design-system gallery (`/__ds`, plan P2.4): every core and product component in both
// themes, one screenshot and one axe check per section, grouped as the DS-Components,
// DS-Product and DS-States artboards group them. Hover and focus are forced through DevTools,
// so a whole row of controls shows the state at once; the four overlays are opened.

import type { Page } from '@playwright/test';
import { frames } from '../support/app';
import { checkA11y } from '../support/axe';
import { FOCUS, forceStates, type ForcedState } from '../support/states';
import { expect, test } from '../support/test';

/** The sample office's times count back from page load: hold the clock at 14:11:30. */
const CLOCK = new Date(2026, 10, 30, 14, 11, 30).getTime();

const SECTIONS = [
  'buttons',
  'fields',
  'selection',
  'navigation',
  'feedback',
  'overlays',
  'table',
  'agent-row',
  'task-card',
  'money',
  'alert',
  'handoff',
  'stream',
  'tap',
  'stat',
  'agent-states',
  'lifecycle',
  'severity',
  'budget-states',
] as const;

/** Everything a pointer or the Tab key reaches. */
const CONTROLS = ':is(a[href], button, input, select, textarea, [tabindex="0"]):not(:disabled)';

const STATES: readonly { name: string; section: string; rules: readonly ForcedState[] }[] = [
  { name: 'buttons-hover', section: 'buttons', rules: [{ selector: `#dsg-sec-buttons ${CONTROLS}`, states: ['hover'] }] },
  { name: 'buttons-focus', section: 'buttons', rules: [{ selector: `#dsg-sec-buttons ${CONTROLS}`, states: FOCUS }] },
  {
    name: 'fields-focus',
    section: 'fields',
    rules: [
      { selector: `#dsg-sec-fields ${CONTROLS}`, states: FOCUS },
      { selector: '#dsg-sec-fields :is(.input-affix, .search)', states: ['focus-within'] },
    ],
  },
  { name: 'selection-hover', section: 'selection', rules: [{ selector: `#dsg-sec-selection ${CONTROLS}`, states: ['hover'] }] },
  { name: 'selection-focus', section: 'selection', rules: [{ selector: `#dsg-sec-selection ${CONTROLS}`, states: FOCUS }] },
  { name: 'navigation-hover', section: 'navigation', rules: [{ selector: `#dsg-sec-navigation ${CONTROLS}`, states: ['hover'] }] },
  { name: 'navigation-focus', section: 'navigation', rules: [{ selector: `#dsg-sec-navigation ${CONTROLS}`, states: FOCUS }] },
];

const OVERLAYS = [
  ['dialog', 'Dialog'],
  ['confirm', 'Dismiss Theo…'],
  ['drawer', 'Drawer'],
  ['popover', 'Popover'],
] as const;

async function openGallery(page: Page, theme: 'day' | 'night'): Promise<void> {
  await page.clock.setFixedTime(CLOCK);
  await page.goto('/#/__ds');
  await page
    .getByRole('group', { name: 'Theme' })
    .getByRole('button', { name: theme === 'day' ? 'Day' : 'Night' })
    .click();
  await expect(page.locator('html')).toHaveAttribute('data-theme', theme);
  await page.waitForFunction(() => document.fonts.status === 'loaded');
  await frames(page);
}

for (const theme of ['day', 'night'] as const) {
  test.describe(theme, () => {
    test.beforeEach(async ({ page }) => {
      await openGallery(page, theme);
    });

    for (const id of SECTIONS) {
      test(id, async ({ page }) => {
        const section = page.locator(`#dsg-sec-${id}`);
        // The LiveStream sample plays a line every 450 ms; compare it once it is quiet.
        if (id === 'stream') await expect(section.locator('.stream__state')).toHaveAttribute('data-idle', 'true');
        await expect(section).toHaveScreenshot(`${id}-${theme}.png`);
        await checkA11y(page, { include: `#dsg-sec-${id}`, name: `${id}-${theme}` });
      });
    }

    for (const s of STATES) {
      test(s.name, async ({ page }) => {
        const section = page.locator(`#dsg-sec-${s.section}`);
        await section.scrollIntoViewIfNeeded();
        const release = await forceStates(page, s.rules);
        await frames(page);
        await expect(section).toHaveScreenshot(`${s.name}-${theme}.png`);
        await release();
      });
    }

    for (const [name, trigger] of OVERLAYS) {
      test(`overlay: ${name}`, async ({ page }) => {
        await page.locator('#dsg-sec-overlays').getByRole('button', { name: trigger, exact: true }).click();
        // The confirm is an alertdialog: it asks before something that cannot be undone.
        const overlay = page.locator('[role="dialog"], [role="alertdialog"]');
        await expect(overlay).toBeVisible();
        await frames(page);
        await expect(page).toHaveScreenshot(`overlay-${name}-${theme}.png`);
        await checkA11y(page, { include: '[role="dialog"], [role="alertdialog"]', name: `overlay-${name}-${theme}` });
        await page.keyboard.press('Escape');
        await expect(overlay).toBeHidden();
      });
    }
  });
}
