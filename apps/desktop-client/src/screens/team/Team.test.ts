// The Team roster's consequences, worded as the engine applies them (`fire_or_freeze`).

import { describe, expect, it } from 'vitest';
import { AGENTS, sampleOffice } from '../dev/gallery-data';
import { benchConsequence } from './Team';

describe('benching', () => {
  it('keeps the work queued for the agent', () => {
    expect(benchConsequence(sampleOffice(), AGENTS.theo)).toBe(
      'Theo is on the bench; benched desks cost nothing. 1 queued task waits for them.',
    );
  });

  it('hands work in progress back to the queue', () => {
    expect(benchConsequence(sampleOffice(), AGENTS.ravi)).toBe(
      'Ravi is on the bench; benched desks cost nothing. TSK-108 and 1 more task went back to the queue.',
    );
  });

  it('says only that when nothing is assigned', () => {
    expect(benchConsequence(sampleOffice(), AGENTS.lena)).toBe('Lena is on the bench; benched desks cost nothing.');
  });
});
