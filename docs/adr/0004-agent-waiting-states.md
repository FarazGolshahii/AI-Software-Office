# ADR-0004: Agent waiting states

- Status: Accepted
- Date: 2026-11-30
- Refs: `agent_prompts_and_sop.md` §3.2; security spec §7; design `DS-States`; plan D3

## Context

The prompts spec puts a consulting agent in `WAITING_FOR_PEER`, and the security spec queues agents for a free stream slot in `WAITING_SLOT`. The design shows both, plus agents waiting on the CEO, as "Waiting". None of these is in the `agents.state` `CHECK`.

## Decision

`agents.state` allows `WAITING_FOR_PEER`, `WAITING_SLOT` and `PAUSED_HITL` as well. All three map to the visible state Waiting (`AGENT_STATE_TO_VISIBLE` in `status.ts`).

## Consequences

The floor draws a dotted link from a waiting agent to whatever it waits on (a colleague, a slot or you).
