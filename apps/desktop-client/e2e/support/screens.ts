// Shared steps of the screen suites (plan Appendix D): one office per spec file, and one
// capture per screen state, a full-length screenshot plus an axe check.

import type { Locator, Page } from '@playwright/test';
import { checkA11y, type A11yOptions } from './axe';
import { startOffice, type Checkpoint, type Office } from './office';
import { expect, test } from './test';

/** Starts the file's office before its first test and stops it after the last. */
export function officeAt(checkpoint: Checkpoint | null): () => Office {
  let office: Office | undefined;
  test.beforeAll(async () => {
    test.setTimeout(180_000);
    office = await startOffice(checkpoint);
  });
  test.afterAll(async () => {
    await office?.stop();
  });
  return () => {
    if (!office) throw new Error('The office did not start.');
    return office;
  };
}

export interface CaptureOptions {
  /** The whole page, not only the window (default). Overlays hold the page still anyway. */
  fullPage?: boolean;
  /** What changes from run to run: temporary folders, ports. */
  mask?: readonly Locator[];
  a11y?: A11yOptions;
}

/** Compares the screen with its approved baseline, then checks it with axe. */
export async function capture(page: Page, name: string, opts: CaptureOptions = {}): Promise<void> {
  await expect(page).toHaveScreenshot(`${name}.png`, { fullPage: opts.fullPage ?? true, mask: [...(opts.mask ?? [])] });
  await checkA11y(page, { name, ...opts.a11y });
}
