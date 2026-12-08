// Appendix D `live` (14:11): $1.42 of $5.00 at $4.56/h, three alerts, 6 of 17 done. Kai and Omar
// work, Ravi is stuck on TSK-108 (rework 3/3), Mia walks a bug report to Ravi, Sara waits, Nora
// and Lena idle, Theo is benched, Sam watches the board. Most screens are drawn at this moment.

import { openApp, settle } from '../support/app';
import { capture, officeAt } from '../support/screens';
import { expect, test } from '../support/test';

const office = officeAt('live');

const heading = (name: string) => (p: import('@playwright/test').Page) => p.getByRole('heading', { name, exact: true });

/** Picks Kai with his name tag on the floor, as Main draws the side panel: his work and live code. */
async function pickKai(page: import('@playwright/test').Page): Promise<void> {
  await page.getByRole('button', { name: /^Kai.*, Frontend, / }).click();
  await settle(page, page.getByRole('button', { name: 'Open the full inspector' }));
}

test.describe('office floor (Main)', () => {
  test('day', async ({ page }) => {
    await openApp(page, office(), '/office', heading('Office floor'));
    await pickKai(page);
    await capture(page, 'live-office');
  });

  test('as it opens, on who needs you', async ({ page }) => {
    // With nobody picked, the side panel shows Ravi, stuck on TSK-108, with Mia's defect report.
    await openApp(page, office(), '/office', heading('Office floor'));
    await expect(page.getByText(/^Defect report from Mia/)).toBeVisible();
    await capture(page, 'live-office-needs-you');
  });

  test('night (Main-Night)', async ({ page }) => {
    // The lighting toggle sets the theme the system choice would: the office starts on "system".
    await page.emulateMedia({ colorScheme: 'dark' });
    await openApp(page, office(), '/office', heading('Office floor'));
    await expect(page.locator('html')).toHaveAttribute('data-theme', 'night');
    await pickKai(page);
    await capture(page, 'live-office-night');
  });

  test('reduced motion', async ({ page }) => {
    await page.emulateMedia({ reducedMotion: 'reduce' });
    await openApp(page, office(), '/office', heading('Office floor'));
    await pickKai(page);
    await capture(page, 'live-office-reduced-motion');
  });
});

test('desk inspector on Kai (Desk-Inspector)', async ({ page }) => {
  await openApp(page, office(), '/office', heading('Office floor'));
  // Kai's name tag on the floor picks him in the side panel, which opens the full inspector.
  await pickKai(page);
  await page.getByRole('button', { name: 'Open the full inspector' }).click();
  await expect(page).toHaveURL(/panel=inspect&agent=/);
  await settle(page, page.getByRole('dialog'));
  await capture(page, 'live-inspector', { fullPage: false });
});

test('alerts and approvals (Alerts)', async ({ page }) => {
  await openApp(page, office(), '/office?panel=alerts', heading('Alerts & approvals'));
  await capture(page, 'live-alerts', { fullPage: false });
});

test('sprint board (Kanban)', async ({ page }) => {
  await openApp(page, office(), '/board', heading('Sprint board'));
  await capture(page, 'live-board');
});

test('status briefing (Standup)', async ({ page }) => {
  await openApp(page, office(), '/board', heading('Sprint board'));
  await page.getByRole('button', { name: 'Status briefing' }).click();
  await settle(page, page.getByRole('dialog', { name: 'Status briefing' }));
  await capture(page, 'live-briefing', { fullPage: false });
});

test('team workflow graph (Workflow)', async ({ page }) => {
  await openApp(page, office(), '/team/workflow', heading('How work moves between desks'));
  await capture(page, 'live-workflow');
});

test('shared library (Library)', async ({ page }) => {
  await openApp(page, office(), '/library', heading('Shared library'));
  await capture(page, 'live-library');
});

test('hire wizard, all five steps (Hire-Identity … Hire-Tools)', async ({ page }) => {
  await openApp(page, office(), '/office', heading('Office floor'));
  await page.getByRole('button', { name: 'Hire agent' }).click();
  await settle(page, heading('Hire an employee')(page));
  // The artboards hire a security lead from the Security Auditor template.
  await page.getByRole('button', { name: 'Security Auditor', exact: true }).click();
  // The draft saves itself 400 ms after a change; the artboard shows it saved.
  await expect(page.getByRole('dialog')).toContainText('Draft saved');
  await settle(page);
  await capture(page, 'live-hire-1-identity', { fullPage: false });
  // [the Next button's words, the step tab's, the baseline's]
  const steps = [
    ['Prompt & duties', 'Prompt & duties', 'prompt'],
    ['Collaboration', 'Collaboration & routing', 'routing'],
    ['Model & cost', 'Model & cost', 'model'],
    ['Tools & permissions', 'Tools & permissions', 'tools'],
  ] as const;
  for (const [i, [next, tab, name]] of steps.entries()) {
    await page.getByRole('button', { name: `Next: ${next}` }).click();
    await expect(page.getByRole('dialog').locator('[aria-current="step"]')).toContainText(tab);
    await settle(page);
    await capture(page, `live-hire-${i + 2}-${name}`, { fullPage: false });
  }
});

test('costs and budget (Budget)', async ({ page }) => {
  await openApp(page, office(), '/costs', heading('Costs and budget'));
  await capture(page, 'live-costs');
});

test('team roster (Team)', async ({ page }) => {
  await openApp(page, office(), '/team', heading('Team'));
  await capture(page, 'live-team');
});

test('settings (Settings)', async ({ page }) => {
  await openApp(page, office(), '/settings', heading('Settings'));
  // The service reports in every five seconds; until it does, its row says it is waiting.
  const service = page.getByText(/^Running since /);
  await expect(service).toBeVisible();
  // Masked: what the running service measures (its start, its memory), and the office's data
  // folder, a new temporary one under your user folder each run.
  await capture(page, 'live-settings', { mask: [service, page.locator('.set-value--path')] });
});
