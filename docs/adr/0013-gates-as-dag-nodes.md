# ADR-0013: Approval gates are DAG nodes

- Status: Accepted
- Date: 2026-11-30
- Refs: `technical_prd.md` §7.2 (`ApproveGate { task_id }`); `agent_prompts_and_sop.md` §3.4; design `Kickoff`, `Approval-Gate`, `Main` pipeline; plan D12

## Context

Gates come from two places: project settings (after requirements, after the blueprint, before delivery) and routes with `require_human_gate`. `ApproveGate` already addresses gates by `task_id`.

## Decision

A gate is a task of kind `GATE` (`tasks.kind`) that waits in `PAUSED_HITL` until `ApproveGate`. Downstream work depends on it like any other task. Board counts exclude gate nodes; the pipeline strip draws them as violet diamonds.

## Consequences

The scheduler needs no special case for gates; the dependency rules already enforce them.
