# ADR-0007: Isometric floor on a top-down tile grid

- Status: Proposed (default applied; owner question 1 in plan §8)
- Date: 2026-11-30
- Refs: `technical_prd.md` §8.3; design `Main`, `Office-Iso`, `Floor`, `DS-Floor-Kit`; plan D6, §1.5

## Context

The technical PRD and the floor kit describe a top-down 32 px tile engine. The main screen in the design uses the isometric Office-Iso scene. A top-down `Floor` component also exists but no screen uses it.

## Decision

The logical model stays a top-down tile grid: A*, desk slots and wings live there. PixiJS renders it isometrically with the Office-Iso projection `P(x, y, z) = [OX + (x − y)·36, OY + (x + y)·18 − z]`. The plan view is optional (P3.11).

## Consequences

One world model serves both projections. If the owner wants the plan view too, it reuses the same layout and state.
