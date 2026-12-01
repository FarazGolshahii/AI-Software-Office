# ADR-0002: Six board columns

- Status: Accepted
- Date: 2026-11-30
- Refs: `technical_prd.md` §8.2; `business_prd_virtual_ai_software_office.md` FR-3.1; design `Kanban`, `DS-States`; plan D1

## Context

The technical PRD describes a 4-column board (Backlog, In Progress, Review/QA, Done). The business PRD and the design both have six: Backlog, Ready, In progress, In review / QA, Blocked, Done.

## Decision

Six columns, mapped from the engine's task states as in DS-States: In progress holds `ASSIGNED`, `EXECUTING`, `PAUSED_HITL` and `REJECTED_REWORK`. Implemented in `apps/desktop-client/src/design/status.ts` (`TASK_STATUS_TO_COLUMN`, `BOARD_COLUMNS`) with unit tests.

## Consequences

Blocked work is visible as its own column; the Ready column shows work waiting only for a free agent.
