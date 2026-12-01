# ADR-0017: `report_progress` built-in tool

- Status: Accepted
- Date: 2026-11-30
- Refs: `agent_prompts_and_sop.md` §4 (layer 1 envelope); design `Main` inspector, `Desk-Inspector`; plan D16, §4.4

## Context

The design shows "Step 4 of 6 · drag and drop", a progress bar, "3 of 5 criteria met" and a numbered reasoning trace. The protocol has no source for any of them.

## Decision

The protocol envelope (prompt layer 1) gives every agent a `report_progress(steps, current, criteria)` tool. The engine stores the result in `tasks.progress_json` and per-criterion status in `acceptance_criteria_json`, and emits `ProgressUpdated`.

## Consequences

Agents that never call the tool still work; their inspector shows no progress bar.
