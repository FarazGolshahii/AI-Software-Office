// Opening the app on a scratch office and waiting until a screen holds still.

import type { Locator, Page } from '@playwright/test';
import type { Office } from './office';

/** `#/office?panel=…` style routes: the path and query the HashRouter reads. */
export type Route = string;

/**
 * Opens `route` against `office`, with `Date.now()` fixed at the office's clock, and waits for
 * `ready` and for every loading state to clear. The daemon and token ride in the page URL
 * (`src/data/endpoint.ts`), ahead of the hash.
 */
export async function openApp(page: Page, office: Office, route: Route, ready?: (page: Page) => Locator): Promise<void> {
  await page.clock.setFixedTime(office.clock);
  const query = new URLSearchParams({ daemon: office.url, token: office.token });
  await page.goto(`/?${query}#${route}`);
  await settle(page, ready?.(page));
}

/** Moves to another route in the same page, without reloading. */
export async function goTo(page: Page, route: Route, ready?: (page: Page) => Locator): Promise<void> {
  await page.evaluate((hash) => {
    location.hash = hash;
  }, route);
  await settle(page, ready?.(page));
}

/**
 * Waits for `ready`, the fonts, no `aria-busy` anywhere (lazy chunks, the first full state, a
 * report still loading), no loading skeleton left (the workflow graph's layout, a ledger page)
 * and two frames for the layout that follows.
 */
export async function settle(page: Page, ready?: Locator): Promise<void> {
  if (ready) await ready.first().waitFor({ state: 'visible' });
  await page.waitForFunction(
    () =>
      document.fonts.status === 'loaded' &&
      !!document.querySelector('#main') &&
      !document.querySelector('[aria-busy="true"]') &&
      !document.querySelector('.skeleton'),
    undefined,
    { polling: 100 },
  );
  await frames(page);
}

/** Two animation frames: whatever measured after the last change has painted. */
export function frames(page: Page): Promise<void> {
  return page.evaluate(() => new Promise<void>((r) => requestAnimationFrame(() => requestAnimationFrame(() => r()))));
}
