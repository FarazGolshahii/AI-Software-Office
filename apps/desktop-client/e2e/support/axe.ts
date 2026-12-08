// axe-core checks (plan P2.4: "axe reports 0 serious violations"). Serious and critical
// violations fail the test; moderate and minor ones are listed on it as annotations, and the
// full results are attached to the report.

import AxeBuilder from '@axe-core/playwright';
import type { Page } from '@playwright/test';
import { expect, test } from './test';

/** WCAG 2.2 A and AA, plus axe's best practices. */
const TAGS = ['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22a', 'wcag22aa', 'best-practice'];

export interface A11yOptions {
  /** Check only inside this selector (a gallery section). */
  include?: string;
  /** Leave these out, with a reason next to each in the caller. */
  exclude?: readonly string[];
  /** Names the attachment when a test checks more than one state. */
  name?: string;
}

type Violation = Awaited<ReturnType<AxeBuilder['analyze']>>['violations'][number];

export async function checkA11y(page: Page, opts: A11yOptions = {}): Promise<void> {
  let builder = new AxeBuilder({ page }).withTags(TAGS);
  if (opts.include) builder = builder.include(opts.include);
  for (const selector of opts.exclude ?? []) builder = builder.exclude(selector);
  const { violations } = await builder.analyze();
  const label = opts.name ? `axe-${opts.name}` : 'axe';
  await test.info().attach(`${label}.json`, { body: JSON.stringify(violations, null, 2), contentType: 'application/json' });
  const blocking = violations.filter((v) => v.impact === 'serious' || v.impact === 'critical');
  for (const v of violations) {
    if (!blocking.includes(v)) test.info().annotations.push({ type: `axe ${v.impact ?? 'minor'}`, description: describe(v) });
  }
  expect(blocking.map(describe), `serious or critical axe violations (${label})`).toEqual([]);
}

function describe(v: Violation): string {
  const where = v.nodes
    .slice(0, 6)
    .map((n) => n.target.join(' '))
    .join(' · ');
  const more = v.nodes.length > 6 ? ` (+${v.nodes.length - 6} more)` : '';
  return `${v.impact} ${v.id}: ${v.help} — ${where}${more}`;
}
