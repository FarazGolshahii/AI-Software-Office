# ADR-0005: Open handoff types

- Status: Accepted
- Date: 2026-11-30
- Refs: `technical_prd.md` §6.1; `agent_prompts_and_sop.md` §2, §5; design `Hire-Routing`; plan D4

## Context

The schema fixes five handoff types, but user-defined routes declare their own (`SECURITY_SIGNED_OFF`, `REWORK_REQUESTED`, …), and the hire wizard shows "Sent as …" per route.

## Decision

`handoffs.handoff_type` is free `TEXT`. The full `HandoffPacket` (summary, artifacts, evidence, defect report, open questions) is stored in `handoffs.packet_json`.

## Consequences

Validation of a handoff type moves from the database to the routing table of the sending agent's current revision.
