# Architecture decision records

One record per decision in `docs/implementation_plan.md` §2, plus the stack baseline, the Windows toolchain finding, the Phase 0 spikes (0023–0028; measurements in `docs/spikes.md`) and the Phase 1 build decisions (0029–0030). **Proposed** records apply their default until the owner answers the open question in plan §8 or the named spike finishes.

| ADR | Decision | Status |
|---|---|---|
| [0001](0001-stack-and-versions.md) | Stack and pinned versions | Accepted |
| [0002](0002-six-board-columns.md) | Six board columns (D1) | Accepted |
| [0003](0003-task-blocked-status.md) | Task status `BLOCKED` (D2) | Accepted |
| [0004](0004-agent-waiting-states.md) | Agent waiting states (D3) | Accepted |
| [0005](0005-open-handoff-types.md) | Open handoff types (D4) | Accepted |
| [0006](0006-free-role-keys.md) | Free-form role keys (D5) | Accepted |
| [0007](0007-isometric-floor.md) | Isometric floor on a top-down tile grid (D6) | Proposed |
| [0008](0008-office-growth.md) | Office growth capacity (D7) | Proposed |
| [0009](0009-client-side-pathfinding.md) | A* runs in the client (D8) | Accepted |
| [0010](0010-git-integration-worktree.md) | Integration worktree for parallel agents, all git work in gix (D9) | Accepted (spike S5) |
| [0011](0011-loopback-websocket.md) | Loopback WebSocket for the worker (D10) | Accepted; S2 confirmed on Windows, macOS to run |
| [0012](0012-interrupt-then-resume.md) | Interrupt, then resume with a scoped directive (D11) | Accepted |
| [0013](0013-gates-as-dag-nodes.md) | Approval gates are DAG nodes (D12) | Accepted |
| [0014](0014-qa-sla-governs.md) | The QA SLA table governs releases (D13) | Accepted |
| [0015](0015-client-ram-measurement.md) | How client memory and start-up are measured (D14) | Accepted for Windows (spike S1) |
| [0016](0016-self-hosted-fonts.md) | Self-hosted fonts (D15) | Accepted, implemented |
| [0017](0017-report-progress-tool.md) | `report_progress` built-in tool (D16) | Accepted |
| [0018](0018-protocol-v1-commands.md) | Protocol v1 command additions (D17) | Accepted |
| [0019](0019-data-locations.md) | Where office data lives (D18) | Accepted |
| [0020](0020-window-close-tray.md) | Closing the window keeps a tray process (D19) | Proposed |
| [0021](0021-night-palette.md) | Night palette for chrome vs floor (D20) | Accepted |
| [0022](0022-windows-dev-toolchain.md) | Local Windows toolchain (windows-gnu today) | Accepted, revisit |
| [0023](0023-wasmtime-runtime-only.md) | Runtime-only Wasmtime with precompiled tools (S3) | Accepted |
| [0024](0024-vector-memory.md) | Vector memory in sqlite-vec; provider embeddings first (S4, D21) | Accepted (owner, 2026-11-30) |
| [0025](0025-containers-bollard.md) | Tier 2 containers through bollard (S6) | Accepted; install proxy open |
| [0026](0026-process-jail.md) | Tier 3 process jail: Job Objects; `setsid` + `killpg` (S7) | Accepted for Windows; macOS measured, no process cap |
| [0027](0027-client-csp.md) | Client content security policy (S1, S2) | Accepted for Windows |
| [0028](0028-pixi-renderer.md) | PixiJS renderer preference: WebGL (S1) | Accepted for Windows |
| [0029](0029-shell-subset-parser.md) | Our own fail-closed shell-subset parser for the command policy (P1.5) | Accepted |
| [0030](0030-scenario-director-office-clock.md) | The golden scenario is directed, on an office clock (P0.6, P1.10) | Accepted |
