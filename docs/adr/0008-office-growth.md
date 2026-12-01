# ADR-0008: Office growth capacity

- Status: Proposed (default applied; owner question 2 in plan §8)
- Date: 2026-11-30
- Refs: `technical_prd.md` §8.3; design `DS-Floor-Kit`, `Office-Iso`, `Hire-Identity`; plan D7

## Context

The specs open a new wing past 6, 12 and 18 employees. The floor kit says wings open at 7 and 13, the hire wizard says "past 12", and Office-Iso draws 8 desks in the base room plus 2 east-wing slots.

## Decision

Wing capacity is a constant of the layout generator (`office-engine::floor`). Default: follow the drawing, with 8 desks in the base room and new wings appended after it.

## Consequences

Changing to 6 per wing is a one-line change plus new visual baselines.
