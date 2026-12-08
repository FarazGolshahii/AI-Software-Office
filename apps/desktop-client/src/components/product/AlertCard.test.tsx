// @vitest-environment jsdom
import { render } from '@solidjs/testing-library';
import { describe, expect, it } from 'vitest';
import { ALERTS, sampleOffice } from '../../screens/dev/gallery-data';
import { AlertCard } from './AlertCard';

const loop = ALERTS.find((a) => a.id === 'alr_loop')!;

function text(alert: typeof loop): string | null | undefined {
  const { container } = render(() => <AlertCard alert={alert} data={sampleOffice()} onAction={() => {}} />);
  return container.querySelector('.alert-card__text')?.textContent;
}

describe('AlertCard', () => {
  it('words a failure loop as the Alerts artboard does, saying once that routing stopped', () => {
    expect(text(loop)).toBe('Mia rejected Ravi’s fix 3 times. Automatic routing stopped at max_rework_cycles = 3. Blocks TSK-113 and TSK-118.');
  });

  it('names the task when the loop has no author, and keeps the message without the details', () => {
    expect(text({ ...loop, agent_id: null })).toMatch(/^Mia rejected TSK-108 3 times\./);
    expect(text({ ...loop, details: {} })).toBe(loop.message);
  });
});
