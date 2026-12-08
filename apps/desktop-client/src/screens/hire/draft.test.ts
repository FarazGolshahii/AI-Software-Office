import { describe, expect, it } from 'vitest';
import { blankBlueprint, readyList, seatName, seatPhrase, setTool } from './draft';

const access = (b = blankBlueprint()) => readyList(b, { seat: 'any open desk', version: 'v1', modelLabel: (id) => id }).find((r) => r.k === 'Access')?.v;

describe('hire summary lines', () => {
  it('counts tools in words that agree with the number', () => {
    const b = blankBlueprint();
    b.capabilities_and_sandbox.allowed_tools = ['fs_read'];
    expect(access(b)).toBe('1 tool · read only');
    b.capabilities_and_sandbox.allowed_tools = setTool(b.capabilities_and_sandbox, 'ast_search', true);
    expect(access(b)).toBe('2 tools · read only');
  });

  it('names a desk inside a sentence without lowering its id', () => {
    const wing = [
      { id: 'E1', wing: 1 },
      { id: 'E2', wing: 1 },
    ];
    expect(seatName({ id: 'B4', wing: 0 })).toBe('Desk B4');
    expect(seatPhrase({ id: 'B4', wing: 0 })).toBe('desk B4');
    expect(seatPhrase({ id: 'E2', wing: 1 }, wing)).toBe('wing 1, seat 2');
    expect(seatPhrase(null)).toBe('any open desk');
  });
});
