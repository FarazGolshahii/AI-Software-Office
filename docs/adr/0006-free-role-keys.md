# ADR-0006: Free-form role keys

- Status: Accepted
- Date: 2026-11-30
- Refs: `agent_prompts_and_sop.md` §1, §6; design `Hire-Identity`, `DS-Icons`; plan D5

## Context

The prompts spec allows "zero hardcoded role lock-in", and the design hires roles such as `SECURITY_AUDITOR`, `TECH_WRITER` and `PERF_OPTIMIZER`. The technical PRD's schema comment lists seven fixed roles.

## Decision

`agents.role` holds a free-form, upper-case `role_key`, unique per project. Starter roles ship as editable templates in `~/.virtual-office/templates/`. Twelve role keys have a glyph in `src/design/icons.ts`; any other role uses the `CUSTOM` puzzle piece.

## Consequences

Routing, board cards and the workflow graph refer to role keys, never to a hardcoded enum.
