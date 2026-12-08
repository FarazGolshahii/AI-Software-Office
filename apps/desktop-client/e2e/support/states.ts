// Interaction states for screenshots (plan P2.4: "all states: default, hover, focus, disabled,
// error"). DevTools forces `:hover`, `:focus` and friends on every matching element at once,
// so one picture shows a whole row of controls in that state, the way the DS boards draw it.

import type { CDPSession, Page } from '@playwright/test';

export type PseudoState = 'hover' | 'focus' | 'focus-visible' | 'focus-within' | 'active';

export interface ForcedState {
  selector: string;
  states: readonly PseudoState[];
}

/** Forces `states` on everything `selector` matches until the returned function runs. */
export async function forceStates(page: Page, rules: readonly ForcedState[]): Promise<() => Promise<void>> {
  const cdp: CDPSession = await page.context().newCDPSession(page);
  await cdp.send('DOM.enable');
  await cdp.send('CSS.enable');
  const { root } = await cdp.send('DOM.getDocument', { depth: -1 });
  for (const rule of rules) {
    const { nodeIds } = await cdp.send('DOM.querySelectorAll', { nodeId: root.nodeId, selector: rule.selector });
    if (!nodeIds.length) throw new Error(`No element matches \`${rule.selector}\`.`);
    for (const nodeId of nodeIds) {
      await cdp.send('CSS.forcePseudoState', { nodeId, forcedPseudoClasses: [...rule.states] });
    }
  }
  return () => cdp.detach();
}

/** Keyboard focus as the ring draws it: the control and any wrapper that lights up with it. */
export const FOCUS: readonly PseudoState[] = ['focus', 'focus-visible'];
