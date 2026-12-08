// The suites' `test`: Playwright's, plus what every page in them needs.
//
// - The dev server's endpoint lookup (`/__office/endpoint`) never reaches the office in your
//   home folder: pages talk only to the office the test opened them on.
// - An uncaught exception in the page fails the test that caused it.

import { test as base, expect } from '@playwright/test';

export const test = base.extend<{ pageErrors: string[] }>({
  pageErrors: [
    async ({ page }, use) => {
      const errors: string[] = [];
      page.on('pageerror', (e) => errors.push(e.stack ?? e.message));
      await use(errors);
      expect(errors, 'uncaught exceptions in the page').toEqual([]);
    },
    { auto: true },
  ],
  context: async ({ context }, use) => {
    await context.route('**/__office/endpoint', (route) =>
      route.fulfill({ status: 503, json: { error: 'The browser suites bring their own office.' } }),
    );
    await use(context);
  },
});

export { expect };
