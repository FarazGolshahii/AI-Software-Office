# ADR-0003: Task status `BLOCKED`

- Status: Accepted
- Date: 2026-11-30
- Refs: `technical_prd.md` §4.3, §6.1; security spec §6.1; QA plan TC-ROUTE-02; plan D2

## Context

Three specs move a task to `BLOCKED` when it reaches `max_rework_cycles`, but the `tasks.status` `CHECK` in the technical PRD's schema does not allow it.

## Decision

Schema v1 adds `BLOCKED` to `tasks.status` (`crates/office-db/migrations/0001_schema_v1.sql`). A blocked task stops automatic routing, raises a Critical alert and shows a red "Rework n/3" tag.

## Consequences

The engine's transition table must include `REJECTED_REWORK → BLOCKED` and `BLOCKED → READY` (after the CEO steps in).
