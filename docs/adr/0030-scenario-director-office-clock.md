# ADR-0030: The golden scenario is directed, on an office clock

- Status: Accepted
- Date: 2026-11-30
- Refs: `implementation_plan.md` P0.6, P1.10, Appendix D; code: `crates/office-engine/src/director.rs`, `crates/office-daemon/src/scenario/`, `crates/office-testkit/fixtures/`

## Context

Plan P0.6 asks for the design's story (*Task Management SaaS MVP*, 13:52 → 14:34, every cost figure) as a deterministic scenario with checkpoints (Appendix D) and playback at 1×, 10× or instant. It drives UI development, visual baselines and tests.

Driving that story through real agent workers and `MockLlmServer` cannot hit the checkpoints exactly: the drawn states are snapshots of a busy office (Mia walking a bug report to Ravi while Kai consults Omar and Sara waits), and the numbers are exact ($1.42 spent, $4.56/h burn, ~34 min to the soft warning). Worker timing would make every one of them approximate, and the burn rate (spend over the last 10 real minutes) would change with the playback speed.

## Decision

1. **Two kinds of scenario.**
   - *Golden* (`fixtures/saas_mvp`): timed **beats** in the fixture, played by an engine **director** (`office_engine::director::Director`) with the scheduler off (`EngineConfig::autopilot = false`). Every beat goes through the engine's own operations: guarded task transitions, the ledger and its budget breakers, alerts, approvals, gates, prompt revisions, taps and resumes, handoff records and walks. The daemon serves the result like any office, so a client cannot tell it from a working one.
   - *Pipeline* (`fixtures/three_agent`): the real agent loop. `--mock` answers each model call from the fixture's script through `MockLlmServer`; `--live` uses the providers connected in the user's office.
2. **An office clock.** `Engine::now()` is the real clock plus an offset (0 in normal use). The player sets it to each beat's scenario time on today's date, and the engine stamps what people see with it: task, alert, approval, document and ledger times, the activity feed, the decision log and the budget's burn-rate window. Costs, burn rate, "Delivered · 42 min" and the clock times in the feed therefore match the design at any playback speed.
3. **Checkpoints are checked.** At each `checkpoint` beat the player compares the live snapshot and the event stream with the fixture: top bar (budget state, spent, burn rate, alerts that need the CEO, running), the board, every agent's state, walks and consults, the library, open alert cards, cost by agent, work on hold, delivery. `office-daemon run --scenario <dir>` prints the report and fails on any mismatch; `crates/office-daemon/tests/scenarios.rs` runs both branches in CI.

## Consequences

- The golden scenario plays in about 0.3 s per branch at `instant` and at any real speed (`--speed 10x`), with `--stop-at <checkpoint>` holding the office at a drawn state for visual baselines.
- The scenario exercises the engine's state machine and breakers, but not the agent loop; the pipeline scenario and the engine tests (`crates/office-engine/tests/engine/`) cover that.
- Engine timestamps that matter to Sam's rules (idle time, alert cooldowns) stay on the real clock; the director runs with the rules off.
- Fixture authors keep the beats consistent with the checkpoints; the player reports any drift.
