# ADR-0012: Interrupt, then resume with a scoped directive

- Status: Accepted
- Date: 2026-11-30
- Refs: `technical_prd.md` §4.2, §7.2; `agent_prompts_and_sop.md` §7.2; design `Tap-Shoulder`; QA plan CHAOS-03; plan D11

## Context

The PRD's `InterruptAgent { agent_id, directive }` pauses and redirects in one step. In the design you tap first, read the agent's reply and change plan, then resume with a directive whose scope you choose (this task only, or a permanent rule).

## Decision

- `InterruptAgent { agent_id, directive? }` pauses the agent at a safe step boundary (stream closed within 25 ms).
- `ResumeAgent { agent_id, directive, scope: TASK | RULE }` resumes it. `RULE` saves a new prompt revision that appends to `constraints_and_rules`.

## Consequences

A rapid barrage of taps keeps only the latest directive (CHAOS-03). Every resume is written to `DECISION_LOG.md`.
