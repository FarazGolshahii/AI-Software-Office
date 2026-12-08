# Virtual AI Software Office — Implementation Plan

**Status:** v1.0 draft · 2026-11-30
**Inputs:** the six specs in `docs/` and the design canvas *Virtual AI Software Office* (34 artboards: 22 app screens and 12 design-system boards, exported to `design/`).
**Stack:** the stack in `technical_prd.md`: a Rust daemon, a Wasmtime sandbox and a Tauri v2 / SolidJS / PixiJS v8 client. Where the docs leave a choice open, this plan marks it **gap-fill** and gives the reason.

How to use this document:

- The design artboards are the **visual spec**. The docs are the **behaviour spec**. Where the two disagree, §2 records the decision.
- Work is split into Phases 0–5 with step IDs (`P1.7`, `P2.14`, …). Every step lists what to build, which design boards and docs it covers, its tests and its **done-when** criteria.
- Phases 1–4 match the four phases in `technical_prd.md` §10. Phase 0 (foundations and de-risking) and Phase 5 (hardening and release, from `comprehensive_qa_stress_testing_benchmark_plan.md`) are added.

## Progress

Phase 0, as of 2026-11-30:

| Step | State | Where |
|---|---|---|
| P0.1 Bootstrap | Done. The workspace builds; `clippy -D warnings` and tests pass; the desktop window opens on Windows | Root `Cargo.toml`, `crates/`, `wasm-tools/`, `xtask/`, `apps/desktop-client/` |
| P0.2 CI | Written, not yet run (no remote) | `.github/workflows/ci.yml` |
| P0.3 Spikes | Windows halves run: S1, S2, S3 (including tree-sitter for `tool-ast`), S5, S6 and S7 done; S4 decided: sqlite-vec, provider embeddings first (§8 questions 4 and 7). macOS halves open. Budgets allocated per component | `docs/spikes.md`, `spikes/`, `docs/budget-ledger.md`, ADR-0010, 0011, 0015, 0023–0028 |
| P0.4 Design, tokens, assets | Done: design exported, tokens, self-hosted fonts, generated icon registry, status model with tests, foundations gallery checked in both themes | `design/`, `apps/desktop-client/src/design/` |
| P0.5 ADRs and contracts | Done: 22 ADRs, plus 6 from the spikes (28); schema v1 checked against SQLite | `docs/adr/`, `crates/office-db/migrations/0001_schema_v1.sql` |
| P0.6 Golden scenario | Done: data consistency-checked, plus the timed beats and checkpoint checks the P1.10 player runs (ADR-0030) | `crates/office-testkit/fixtures/saas_mvp/scenario.json` |

Phase 1, as of 2026-11-30. Built and tested on Windows; macOS not run yet, and CI is written but has not run (no remote).

| Step | State | Where |
|---|---|---|
| P1.1 `office-protocol` | Done: entities, 34 events, 43 commands, envelope and frames, error codes; MessagePack with named fields plus JSON; 117 ts-rs bindings; Rust → TypeScript parity test over every frame | `crates/office-protocol`, `apps/desktop-client/src/protocol` |
| P1.2 `office-db` | Done: schema v1 and migrations, one writer thread and a reader pool (WAL), repositories, the event log. WAL write p99 1.46 ms | `crates/office-db` |
| P1.3 `office-daemon` | Done: data directory and single-instance lock; loopback WebSocket with the Origin allowlist, `Hello{token}` first, close codes 4001 / 4002, replay ring of 500 or a snapshot, 1/60 s coalescing; control pipe / socket; event bus persisting in emit order; redacting logs; graceful shutdown; `serve`, `run`, `doctor`, `ctl`. TC-WIRE-01 … 03 pass | `crates/office-daemon` |
| P1.4 `office-llm` | Done: OpenAI-compatible (OpenRouter), Anthropic (cache breakpoints after layers 1, 2 and 4) and Ollama adapters; backoff 1 / 2 / 4 s, then the fallback model; first-byte timeout; cancel under 25 ms; pricing; keychain. `MockLlmServer` and contract tests | `crates/office-llm`, `crates/office-testkit` |
| P1.5 `office-sandbox`, `wasm-tools` | Done: runtime-only Wasmtime; `tool-fs`, `tool-git`, `tool-ast` precompiled (2.02 / 2.08 / 10.51 MB); path policy; our own shell parser and the command policy (ADR-0029); streaming redaction; Tier 3 runner (Job Objects, process groups). SEC-FS and SEC-CMD penetration tests pass | `crates/office-sandbox`, `wasm-tools/` |
| P1.6 Git safety | Done: integration worktree, raw-byte snapshots with exact per-file undo, task branches landing after QA, `main` never moves | `crates/office-sandbox/src/git.rs` |
| P1.7 `office-engine` | Done: guarded state machine, DAG and topology checks, scheduler and routing, gates, file leases, 5-layer prompts, the agent loop with every built-in tool, tap and resume, consults, budget breakers and caps, crash recovery, the low-disk guard, starter templates. TC-DAG-01 … 04, TC-LOCK-01/02, TC-ROUTE-01/02, TC-PEER-01, TC-BUDGET-01/02, TC-UI-03 and the CHAOS-01 / CHAOS-03 logic pass against `MockLlmServer` | `crates/office-engine` |
| P1.8 `office-scrum` rules | Done: 2-second rules, projections, rules-only briefing, decision log | `crates/office-scrum` |
| P1.9 Floor layout | Done: base room 18 × 13, wings of 8, open-desk slots, allocation and validation | `crates/office-engine/src/floor.rs` |
| P1.10 Exit harness | Done on Windows: the golden scenario reproduces every Appendix D checkpoint on both branches; the three-agent pipeline builds and tests a small Node.js library with scripted models. Idle daemon RSS 20.0 MB, 21.0 MB with a delivered project (pass ≤ 22 MB; release build). The daemon binary was 0.8 MB over its installer allocation; after the size pass (`opt-level = "s"`, unused SQLite extensions dropped) it is 4.95 MB compressed against 6.0 MB, idle RSS 19.1 / 20.1 MB (`docs/budget-ledger.md`). Open: a `--live` run (needs a provider key) and the macOS runs | `office-daemon run`, `crates/office-testkit/fixtures/` |

Phase 2, as of 2026-12-08. Built on Windows and checked in the browser against real daemons (the golden scenario and the three-agent pipeline), in a debug desktop build, and by the Playwright screenshot and axe suites. Its exit items are met on Windows. You approved the visual baselines for Appendix D on 2026-12-08: the 101 captures in the review sheet, which lists the known differences from the artboards. Eight of them were re-taken since for late-joining pages (below). macOS has not been run and the installer bundle has not been built.

| Step | State | Where |
|---|---|---|
| P2.1 Tauri v2 shell | Done on Windows (debug build): finds the service on the control channel, else starts `office-daemon serve` detached from beside the app (`--dev` in debug builds), waits for it to answer and hands the endpoint to the webview (`daemon_endpoint`); tray with Open office, Pause / resume all, Quit app, Quit service; closing the window keeps the tray while a relay thread turns new "needs you" alerts into notifications (ADR-0020); dialog, notification, opener, single-instance and window-state plugins; the ADR-0027 CSP; the window paints `#F4F3EF` at once. Checked: one click started the daemon and connected, the daemon outlived the app, and a relaunch attached to it. Not run: `pnpm tauri:bundle` | `apps/desktop-client/src-tauri/` (`daemon.rs`, `control.rs`, `home.rs`, `tray.rs`, `relay.rs`, `wire.rs`, `tauri.bundle.conf.json`), `cargo xtask sidecar` |
| P2.2 SharedWorker data layer | Done: SharedWorker, else a dedicated Worker, else an in-page hub; `Hello{token, last_seen_seq}`, reconnect with backoff, MessagePack; one reducer (`applyEnvelope`) for worker and page; RPC by request id; 5,000-line rings per agent and stream, flushed to watchers at 30 Hz; the endpoint comes from the URL, Tauri or the dev server's `/__office/endpoint`, retried with backoff. TC-WIRE-01/02 and TC-UI-03 pass end to end through the hub against a debug daemon | `apps/desktop-client/src/data/`, `src/workers/data.worker.ts`, `src/data/hub.e2e.test.ts` |
| P2.3 Solid app shell | Done: stores patched with `reconcile` / `produce`, derived selectors; hash routes; drawers and dialogs from `?panel=` / `?dialog=` with focus trap, Esc and focus return, opened once the first full state is in; system / day / night theme and reduced motion; toasts with Undo; the reconnecting banner | `src/stores/`, `src/components/shell/`, `src/components/ui/Overlay.tsx` |
| P2.4 Design-system components | Done: components and the `/__ds` gallery in both themes; Playwright suites (`pnpm test:ui`, 88 tests in Chrome at 1440 × 900). The `ds` project captures each gallery section, the foundations, forced hover and focus states and the four overlays in day and night (68 images). The `screens` project captures every Appendix D checkpoint (33 images, the floor also at night and with reduced motion), each file against its own scratch daemon that plays the golden scenario to the checkpoint (`--stop-at`) and holds the engine clock, with the page clock held too and machine-specific values masked. axe (WCAG 2.0–2.2 A and AA, best practices) runs with every screen, gallery section and overlay: 0 violations. Baselines are Windows renders, approved on 2026-12-08 | `src/components/ui/`, `src/components/product/`, `src/screens/dev/DsGallery.tsx`, `e2e/`, `playwright.config.ts` |
| P2.5 Onboarding | Done: provider cards with Test connection (`TestProvider`); folder checks (`CheckWorkspace`, "Initialize Git here" sends `InitGitRepo`); team templates (`GetTemplates`); sandbox detection; ask-me switches; default budget | `src/screens/onboarding/` |
| P2.6 TopBar and Kickoff | Done: top bar with the six-state budget gauge, alerts bell, briefing and hire; Kickoff at `/desk` with projects, budget presets and caps, gate switches, crew, Save draft / Start project | `src/components/shell/TopBar.tsx`, `src/screens/desk/` |
| P2.7 Approval gate | Done: deliverable tabs (Markdown with micromark + GFM, CSS-token swatches, images), Sam's pre-check, what unlocks, decision note, approve / send back (`GetGateReview`, `ApproveGate`) | `src/screens/gate/` |
| P2.8 Office floor page | Done, with the placeholder stage: pipeline strip, HUD, critical toast, legend; side panel Inspector (per kind) / Team / Activity | `src/screens/office/` (`Office.tsx`, `FloorStage.tsx`, `SidePanel.tsx`) |
| P2.9 Desk inspector | Done: CodeMirror 6 live view in stream mode, Reasoning, Prompt & config with roll back (`RollbackAgentRevision`), History (summaries from `GetTaskHistory`), footer Tap / Reassign / Bench / Undo last turn. TC-UI-01 passes (below) | `src/screens/office/InspectorDrawer.tsx`, `history.ts`, `src/components/product/CodeView.tsx`, `codeStream.ts` |
| P2.10 Tap on the shoulder | Done, with question mode for `ask_ceo`. Checked on the golden run: the tap stopped Omar mid-task ("Paused · waiting for you") | `src/screens/office/TapDrawer.tsx` |
| P2.11 Alerts drawer | Done: All / Needs you / Security, every card type, the "Always allow" standing permission, the empty state | `src/screens/alerts/`, `src/components/product/AlertCard.tsx` |
| P2.12 Sprint board | Done: six columns; native drag and drop along legal moves; keyboard mover; 220 ms motion; rank reorders (`ReorderTask`); drop on an idle agent (`AssignTaskManually`); "Graph" opens the workflow page | `src/screens/board/Board.tsx`, `src/lib/rank.ts` |
| P2.13 Status briefing | Done (`RequestStandup`) | `src/screens/board/BriefingDialog.tsx` |
| P2.14 Hire wizard | Done: five steps, local draft autosave, templates and clones, the insertion helper, live `ValidateTopology`, `EstimateCost`, `GetCompiledPrompt`, edit mode (`UpdateAgentBlueprint`). Checked end to end: hired Norah through all five steps; she took the chosen desk and shows on the floor and in Team | `src/screens/hire/` |
| P2.15 Team roster | Done: Roster / Workflow, preset import and export, Bench / Resume (checked both ways), Dismiss with the inline confirmation | `src/screens/team/Team.tsx` |
| P2.16 Workflow graph | Done: elkjs lays out the handoff graph; rework and consult lines are routed around the desks afterwards | `src/screens/team/` (`Workflow.tsx`, `flow.ts`, `flowLayout.ts`) |
| P2.17 Costs and the cap dialog | Done: tiles, SVG spend chart, breakdowns, breakers with Edit limits, ledger with CSV export; the cap dialog opens on freeze (`UpdateBudgetLimit`); pricing editor | `src/screens/costs/` |
| P2.18 Settings | Done, bound to `GetSettings` | `src/screens/settings/` |
| P2.19 Library | Done, plus "Add a document" (`AddDoc`) | `src/screens/library/` |
| P2.20 Project delivered | Done: KPIs, verification from QA evidence, outputs, timeline, merge view (`GetDeliveryReport`, `GetIntegrationDiff`). Checked on the three-agent pipeline run | `src/screens/delivered/`, `src/components/product/DiffView.tsx` |

The golden scenario now delivers real files. Its commit beats write each task's files on the task branch (`ai-office/task-<seq>`), the engine lands the branch when the task is done, and the decision log is committed on the integration branch at delivery (`OfficeRepo::commit_integration`), so the delivery report reads the same Git history a live run produces. QA handoffs carry their test evidence and open questions, the plan carries its story count, and the `done` checkpoint's check compares the report with Appendix D: first working build 31 min (the first QA approval whose run passed), 15 of 17 done without you (`stepped_in`: TSK-108 and TSK-111), 4 stories at $0.71, every verification command, the delivered folders and both open questions. The blueprint documents carry the content the Approval-Gate and Library artboards show.

The daemon gained seven queries for the client, for 34 events and 50 commands: `GetTemplates`, `GetSettings`, `CheckWorkspace`, `InitGitRepo`, `GetGateReview`, `GetDeliveryReport` and `GetIntegrationDiff` (`crates/office-engine/src/queries.rs`; the diff comes from `integration_changes` in `crates/office-sandbox/src/git.rs`). `GetTaskHistory` now returns a readable summary per event and leaves out the events that only drive the floor (`crates/office-engine/src/history.rs`).

A page that joins while work is under way now shows it at once.

- **What the snapshot carries:** each agent's recent stream text (`streams`) and who read each document (`doc_readers`). No new commands or events.
- **Stream tails** (`crates/office-daemon/src/tails.rs`):
  - The last 8 KiB of each stream, cut at a line start, with line numbers kept. At most 12 files per agent.
  - Cleared the way the client's buffers are: reasoning on a task change, code when the next turn starts, everything on dismissal.
- **Exactly once:** the bus applies and broadcasts every envelope under one lock, and a connection subscribes under the same lock. So each chunk reaches a page once, in the tails or live.
- **Readers:** each agent's latest read per document, from `doc_reads`.
- **Client:** it seeds its rings from the tails (`StreamStore.sync`), keeping a ring and its epoch when the tail continues it. The Library lists readers, newest first; the artboard orders two of its lists oldest first.
- **Golden scenario:** it gained `read` beats and Kai's reasoning and code from the Desk-Inspector artboard.
- **Smaller fixes on the way:**
  - The code view follows the start of the newest line, and its scroller can take focus (axe `scrollable-region-focusable`).
  - The side panel's mini live view keeps the newest line and the caret in sight.
- **Re-taken baselines:** the live inspector and library, the floor (default, night, reduced motion), the warning floor, and the gallery's stream sample in both themes.

Tests and checks:

- `pnpm --filter desktop-client test`: 346 tests in 27 files pass. That includes the end-to-end hub tests (TC-WIRE-01/02, TC-UI-03) in `hub.e2e.test.ts`. They start a debug daemon from `OFFICE_DAEMON_BIN`, else `$CARGO_TARGET_DIR`, else the repo's `target/`, and skip themselves when none is built. A stale daemon makes them fail instead, as an old one in the repo's `target/` did on 2026-12-08, so set `CARGO_TARGET_DIR` as in the setup notes. `tsc` is clean for both configs.
- Rust: the 294 workspace tests pass, clippy is clean (the workspace, and `desktop-client` on its own), and `cargo fmt --all --check` is clean. SEC-FS-04 (fuel running out within 100 ms) once took 206 ms while every test binary ran at the same time; it passes on its own.
- **P2.4 suites** (`pnpm --filter desktop-client test:ui`; build the daemon first with `cargo build -p office-daemon`): 88 tests pass and compare clean against the baselines in two runs in a row. `--project ds` runs the gallery without a daemon; `--update-snapshots=all` rewrites the baselines, which then need a review. One run failed because the machine's network changed mid-test (Chrome's `ERR_NETWORK_CHANGED`); it passed on its own.
- **TC-UI-01** (`pnpm --filter desktop-client test:tc-ui-01`): the app's production build in headless Edge or Chrome, with the real SharedWorker, store, Office screen and Inspector, against a stand-in daemon that streams 10,000 lines of code and 10,000 of reasoning for each of 8 agents while one agent's live code is open. It passed 3 runs out of 3 in Chrome: longest main-thread task 11.96, 13.66 and 14.61 ms (limit 16), about 37 % busy, p95 about 5.5 ms. On 2026-12-07, on the Balanced plan, Edge took 8.68 and 14.2 ms and Chrome 10.64 ms. Chrome had one 23.3 ms frame in another run, and Edge 26.56 ms in the run that had just closed two leftover browsers (below). After the late-page work, two runs on a quiet machine took 15.73 and 15.45 ms (38–39 % busy), so the margin is thin. One run straight after the browser suites took 20.62 ms. The 16 rings hold at most 5,000 lines each, and the code view shows lines 5,001–10,000. Exit code 0 pass, 1 fail, 2 error or inconclusive (the stand-in could not keep its pace); the report goes to `target/tc-ui-01/report.json`. `--browser` or `$TC_BROWSER` picks the browser; otherwise the first of Edge and Chrome that starts headless is used, which is Edge here.
- The 16 ms limit needs steady processor clocks. On the Windows Balanced plan, earlier runs now and then had one 17–24 ms frame in which the same work ran 3–5× slower, and keeping one core busy removed it. Use a high-performance plan or a dedicated runner when the result matters.
- Each run uses a throwaway browser profile in the temp folder. Edge on Windows relaunched itself, and the old script mistook it for a browser not allowed to run headless. It moved on to Chrome and left the relaunched Edge running: seven of them were found a day later, holding 2.5 GB of memory and 3.1 GB of profiles. Edge now starts with `--edge-skip-compat-layer-relaunch`, and without component updates, background networking or the crash handler. A run closes the browser on its profile through DevTools, whichever process that is, and deletes the profile, trying again while the browser quits. It also clears what a stopped run left once that is an hour old, and the report lists anything it could not remove.
- What it took to pass TC-UI-01:
  - stream epochs, so a reconnect never mixes old and new lines;
  - the code view's stream mode, which parses 40-line steps in their own tasks and shows them in one update;
  - a cached selection (`keepSelection`) instead of reading it back each frame;
  - the compositor-only live ring;
  - no per-property spans in highlighted code;
  - a cheap `tail` rendered with `<Index>`;
  - no line wrapping in the streaming view.
- In the browser on real daemons:
  - Every route renders live data, and the drawers and dialogs open.
  - The inspector tabs, the gate's decided state, the library viewer, the Delivered page (with real verification and outputs), the merge view and the reconnecting banner work.
  - Exit items checked: one-click launch (above); hiring and benching agents; live code streaming in the inspector (TC-UI-01); interrupting an agent mid-task with Tap.
- Fixed during these checks:
  - `Field` rebuilt its input whenever any error on the form changed, so the caret dropped out while typing; covered by `Field.test.tsx`.
  - Drawers and dialogs now wait for the first full state, so a cold start straight onto `?dialog=hire` finds the saved draft and offers a free name.
  - Tall steps of the hire wizard squeezed its step tabs.
  - The hire summary said "1 tools", and the hire toast now names the desk the way the wizard does.
- Fixed during the baseline review, against the artboards:
  - A benched agent keeps the work queued for them and picks it up when back; only a dismissal hands it on. The golden scenario assigns every task its owner (`Director::assign`), so the board, the briefing, the costs table and the cap dialog's "On hold" list name who holds each task.
  - The briefing's "In progress" leaves out work waiting for review; Team says what benching someone will hold up.
  - Alerts stack in the DS-States order (critical, needs you, warning, security, info). The failure-loop card says who rejected whose fix ("Mia rejected Ravi's fix 3 times"). The bottleneck alert offers "Hire a clone of Ravi" and opens the wizard on his blueprint. On the runaway branch it now clears at 14:20, when Ravi is down to two open tasks, as it already did on the happy one. The soft-cap screens therefore show only Sam's warning, and the bell reads 1.
  - The Security Auditor template's mission and constraints read as the Hire-Prompt artboard does.
  - The delivery report's timeline says who did each phase ("Omar and Lena, 4 tasks") and where you stepped in; the cap dialog says when the cap was hit.
  - The workflow page marks its skeleton busy, so nothing reads the page before the graph is drawn; the gallery's state pills keep their own width; the settings page shows branch names without font ligatures (`task-<id>` had turned into an arrow).

Open for Phase 2:

- After a short reconnect the daemon replays the missed events (fewer than 500), but not the token chunks sent in the gap; only a snapshot carries stream tails.
- Sam's gate pre-check comes from rules and does not yet raise "needs your call" items such as a status-name mismatch (P4.2).
- The browser suites are not in CI: they need the daemon build and a baseline set per platform (macOS has none yet).
- The sandbox opens the network for an approved install command as a whole, not per host, so the install card names "the package registry" rather than a host.
- macOS: the desktop shell, SharedWorker in WKWebView (the S2 fallback), the launch check.
- `pnpm tauri:bundle` (`cargo xtask sidecar` copies the daemon in as the `externalBin` sidecar, then `tauri build`) has not been run, and no installer has been checked.
- TC-UI-01 is not in CI.
- The client measures durations with its own clock. Under scenario playback the office clock is shifted (`Office::set_clock`), so durations against new events read long there: an agent hired seconds earlier shows "idle 569 min". In normal use both clocks are the machine's. A server time in the snapshot would remove the difference.

Phase 1 behaviour seen during Phase 2 (not changed):

- `OfficeSnapshot.running` requires an active, running, unfrozen project with disk to spare, but `OfficeRunState` is only emitted on pause and resume. The flag can go stale between snapshots.
- The control pipe's name is a hash of the home path exactly as spelled, so `ctl` with forward slashes misses a daemon started with backslashes.
- `sec_fs_04_fuel_exhaustion` asserts a 100 ms bound. It failed once while a heavy scan ran in parallel, and passes alone and in four full runs.

Local Windows builds currently use the GNU toolchain with a space-free `CARGO_TARGET_DIR`. Installing the MSVC C++ workload is recommended (ADR-0022).

## Contents

1. [Design analysis](#1-design-analysis)
2. [Conflicts and gaps: decisions](#2-conflicts-and-gaps-decisions)
3. [Stack and repository](#3-stack-and-repository)
4. [Data and protocol contract v1](#4-data-and-protocol-contract-v1)
5. [Step-by-step plan](#5-step-by-step-plan)
6. [Test and quality-gate mapping](#6-test-and-quality-gate-mapping)
7. [Risk register](#7-risk-register)
8. [Open questions for you](#8-open-questions-for-you)
- [Appendix A — `tokens.css`](#appendix-a--tokenscss)
- [Appendix B — Glyphs, icons and role keys](#appendix-b--glyphs-icons-and-role-keys)
- [Appendix C — Day-1 commands (Windows)](#appendix-c--day-1-commands-windows)
- [Appendix D — Golden scenario checkpoints](#appendix-d--golden-scenario-checkpoints)

---

## 1. Design analysis

### 1.1 What the canvas contains

**App screens** (canvas page "App screens"; every artboard is a fluid page designed at 1440 px):

| # | Artboard | Kind | Route / overlay | What it is | Step |
|---|---|---|---|---|---|
| 1 | Onboarding | Full page, no top bar | `/onboarding` | 4-step first-launch wizard: model provider and key test, workspace folder and safety checks, team template, safety and limits | P2.5 |
| 2 | Kickoff | Page | `/desk` | "Your desk": projects list, brief, budget-cap presets, approval-gate switches, crew and "What happens next" | P2.6 |
| 3 | Approval-Gate | Page | `/gate/:gateId` | Blueprint sign-off: deliverable tabs, Sam's pre-check, "Unlocks when you approve", decision note | P2.7 |
| 4 | Main | Page | `/office` | Office floor: pipeline strip, isometric floor, HUD (lighting, zoom), alert toast, legend, side panel (Inspector / Team / Activity) | P2.8 + P3 |
| 5 | Main-Night | Theme variant of 4 | `/office` with night lighting | Same screen, night palette | P2.3 + P3.5 |
| 6 | Desk-Inspector | 560 px drawer over Main | `/office?panel=inspect&agent=:id` | Live work (code stream), Reasoning, Prompt & config (versions, rollback), History | P2.9 |
| 7 | Tap-Shoulder | 560 px drawer over Main | `?panel=tap&agent=:id` | Pause and redirect: chat, change plan, "Remember this as", resume or discard | P2.10 |
| 8 | Alerts | 460 px drawer over Main | `?panel=alerts` | Alerts and approvals: failure loop, install approval, bottleneck, security block, fallback, idle | P2.11 |
| 9 | Kanban | Page | `/board` | Sprint board: Scrum advisories, 6 columns, filters, search, drag and drop | P2.12 |
| 10 | Standup | 720 px dialog over Board | `?dialog=briefing` | Scrum Master status briefing | P2.13 |
| 11 | Workflow | Page | `/team/workflow` | Graph of every routing rule: handoff, rework, consult, gates | P2.16 |
| 12 | Library | Page | `/library/:docId?` | Shared docs (pinned / design / decisions), viewer, versions, readers, code index | P2.19 + P4.1 |
| 13–17 | Hire-Identity … Hire-Tools | 1080 px dialog over Main | `?dialog=hire&step=1..5` | Hire wizard: identity and desk, prompt, routing, model and cost, tools and permissions | P2.14 |
| 18 | Budget | Page (1400 px tall) | `/costs` | Stat tiles, spend-vs-cap chart, costs by employee / model / task, circuit breakers, live ledger | P2.17 |
| 19 | Budget-Frozen | 680 px dialog over Main (frozen scene) | `?dialog=cap` | Budget cap reached: tasks on hold, raise options, where the money went | P2.17 |
| 20 | Team | Page | `/team` | Roster table, bench / resume / dismiss, Sam's suggestion, team presets | P2.15 |
| 21 | Settings | Page (2480 px tall) | `/settings#:section` | 8 sections: providers, concurrency, sandbox, command policy, git, recovery, privacy, background service | P2.18 |
| 22 | Complete | Page | `/projects/:id/delivered` | Delivery report: KPIs, verification, outputs, cost, timeline, open questions | P2.20 |

**Design-system boards** (canvas page "Design system"):

| Board | Defines | Lands in code |
|---|---|---|
| DS-Overview | Principles, colour jobs, three typefaces, five states | `design/README.md` |
| DS-Color | Neutrals, action / decision / danger, status colours (light and dark), data ramps, avatar tints, dark theme | `src/design/tokens.css` (Appendix A) |
| DS-Type | Three families, a 12-step scale, 6 typography rules | tokens and text classes |
| DS-Layout | Spacing, app shell, radius, elevation, motion | tokens and layout primitives |
| DS-Icons | 40 interface icons, 12 role glyphs, 5 status glyphs | `src/design/icons.ts` (Appendix B) |
| DS-States | Agent, task, alert and budget states and how each looks | `src/design/status.ts` and the engine state mapping |
| DS-Components | Buttons, fields, selection controls, navigation, feedback, dialog, table, empty state | `src/components/ui/*` |
| DS-Product | AgentRow, TaskCard, BudgetGauge, PipelineStrip, ScrumAlert, HandoffPacket, DefectReport, LiveStream, ShoulderTap / Consult, StatTile | `src/components/product/*` |
| DS-Floor-Kit | Tiles, walls, zones, desks, people, signals, growth rules, draw order, level of detail | `src/office-canvas/*` |
| Floor | Top-down floor-plan component (not used by any screen) | optional plan view (P3.11) |
| TopBar | Top bar with 6 budget states, day / night, alert badge, run toggle | `src/components/shell/TopBar.tsx` |
| Office-Iso | Isometric office scene (procedural vector art), 5 scenes, day / night | `src/office-canvas/` (Phase 3) |

### 1.2 Visual language (exact values in Appendix A)

- Warm neutral surfaces carry the work. Colour is spent only on state, actions and money.
- **Blue** (`#2F55D4`) is for actions. **Violet** (`#7445D6`) is for every decision that belongs to you: approve, gate, override, raise the cap. **Red** is for removal and stopped work. Amber, orange, green and grey are agent states.
- People see **five agent states**, each shown as a colour, a glyph and a word, never colour alone.
- **Three typefaces:** Space Grotesk for titles, Inter for the interface, JetBrains Mono for every number, ID, path and line of code.
- A 4 px grid; radii from 6 to 16; four elevations; motion at 80 / 140 / 220 / 360 ms; avatars walk 1 tile per 280 ms; streams flush 30 times a second. Reduced-motion variants are defined.
- Light and dark themes. The dark theme was chosen step by step, not inverted. The floor has its own day and night palettes.
- Copy is sentence case. Nothing is smaller than 11 px. Emphasis comes from weight, not colour.

### 1.3 Status model (one mapping shared by the engine and the UI)

| Visible state | Engine agent states | On the floor | You can |
|---|---|---|---|
| Idle | `IDLE` | Green screen, mug on the desk, no papers | Assign, bench, dismiss |
| Working | `MOVING`, `THINKING`, `CODING`, `TESTING` | Amber pulse, glowing screen, paper stack = queue depth | Inspect, tap on the shoulder |
| Waiting | `WAITING_FOR_PEER`, `WAITING_SLOT`, `PAUSED_HITL` | Orange ring; a dotted link shows who or what it waits on | Approve, answer, reassign |
| Error | `BLOCKED` | Red beacon blinks three times, then a steady halo | Review the defect, tap in, hire help |
| Paused | `FROZEN` (benched or budget cap) | Dimmed desk (72 %), dark screen | Resume, raise the cap |

- **Board columns:** Backlog `[BACKLOG]` · Ready `[READY]` · In progress `[ASSIGNED, EXECUTING, PAUSED_HITL, REJECTED_REWORK]`, plus a violet "Needs you" tag while `PAUSED_HITL` · In review / QA `[IN_REVIEW]` · Blocked `[BLOCKED]`, plus a red "Rework n/3" tag · Done `[DONE]`.
- **Alert severities:** Critical, Needs you, Warning, Security, Info.
- **Budget states:** Running, Soft cap (80 % or more, amber), Frozen (100 %, red, "Paused"), Complete (green note). The top bar adds Draft ("Not started") and Gate ("On hold", violet).

### 1.4 Navigation map

```mermaid
flowchart LR
  FL[First launch] --> OB[Onboarding · 4 steps]
  OB --> KD[Your desk · Kickoff]
  KD -->|Start project| OF[Office floor]
  OF -->|gate reached| GT[Approval gate]
  GT -->|Approve| OF
  OF --> DI[Desk inspector] --> TS[Tap on shoulder]
  OF --> AL[Alerts and approvals]
  OF --> HW[Hire wizard · 5 steps]
  OF -->|cap hit| BF[Budget cap reached]
  OF -->|last card done| CP[Project delivered] --> KD
  TB{{Top bar}} --> OF & BD[Sprint board] & LB[Library] & CS[Costs] & TM[Team] & ST[Settings] & AL & HW & SB[Status briefing]
  BD --> SB
  BD <--> WF[Workflow graph]
  TM <--> WF
```

Floor hotspots: "Your desk" goes to `/desk`, "Sprint board" to `/board`, "Library" to `/library`, "Sandbox · n of 2 busy" to `/settings#sandbox`, and "+ Hire" or an open desk opens the hire wizard. Clicking an agent's name tag selects that agent in the side-panel inspector.

### 1.5 The office floor scene (Office-Iso → PixiJS v8)

The main floor is **procedural vector art**. The Office-Iso artboard builds every object from boxes, polygons, ellipses and rounded rectangles, so it ports straight to PixiJS `Graphics` and needs no sprite sheet.

- **Projection:** `P(x, y, z) = [OX + (x − y)·36, OY + (x + y)·18 − z]` with `OX = 510` and `OY = 168` in a 1200 × 760 frame. One tile is a 72 × 36 diamond (2:1 isometric).
- **Room:** floor of 18 × 13 tiles on a 16 px slab, with a 3.5 % ink grid. Back walls are 150 tall on `x = 0` and `y = 0`, with baseboard and caps.
- **Windows:** four on the `y = 0` wall at x 3.2–5.8, 6.6–9.2, 10.0–12.6 and 14.4–17.0 (z 48–132), each with a sky gradient and a skyline. Lit windows at night; sunlight patches on the floor by day.
- **Sprint board** on the left wall (y 2.0–5.6, z 50–128). It has six coloured column heads and up to five cards per column, so it **mirrors the real column counts**. Sam (Scrum Master) stands beside it at (1.35, 3.85).
- **Sandbox racks** at x 0.3 and 1.2: 6 × 2 LEDs, alternate amber and blinking when a build runner is busy, otherwise green.
- **CEO glass office** in the corner x 13–18, y 0–3.6: floor wash, glass walls with a door gap, your desk (blue screen) and an empty chair.
- **Shared library:** two bookshelves at x 0.05, y 8.1 and y 10.25. Also a round table, a sofa and a floor lamp that glows at night. Plants at three spots.
- **Desks:** 2 × 1 tiles. Row A at y 5.0 and row B at y 8.6, x = 3, 6, 9 and 12, with east-wing ghost desks at (15.2, 5.0) and (15.2, 8.6). Each desk has a monitor whose screen colour follows the agent's state, a glow, text lines while active, a keyboard, a chair, a paper stack equal to the queue depth, a mug when idle, a blinking red beacon on error, and is dimmed when paused.
- **People:** seated (at desk x + 1, y + 1.55) or standing and walking. Each person has a shirt with highlight and lowlight, skin, hair and one of three styles (long, short, bun). Shirt colour is a saturated version of the person's identity tint.
- **Halos:** an isometric ellipse under each person in the state colour (fill α 0.14 by day, 0.22 at night, plus a stroke). The selected agent gets a dashed blue ring.
- **Overlays (HTML):** name tags above heads, hotspot chips, a "?" consult bubble on a dotted curved link between two agents' heads, and a walking path drawn as a dotted line with an arrival chevron.
- **Scenes:** `live`, `tap`, `frozen`, `kickoff` and `done`, each in day and night. Depth sorting uses `k ≈ x + y` plus per-object offsets.

The floor kit's rules (DS-Floor-Kit) apply on top:

- Tiles are 32 px on the logical grid.
- A desk takes 4 × 2 tiles with a one-tile aisle in front. Open desks are dashed and clickable.
- Paths never cross a desk, and two walkers never share a tile.
- Draw order: floor, zones, furniture, paths, avatars, name tags, beacons.
- Below 75 % zoom, name tags become tokens; below 50 %, tokens become state dots.
- Handoff burst: 4 blue specks for 400 ms. Working pulse: every 1.6 s.

### 1.6 Design gaps: needed by the docs or flows but not drawn

Build these from DS patterns; no new visual language is needed.

| Gap | Build it as |
|---|---|
| Answering an agent's question (Nora "asks you questions") | Tap-on-shoulder drawer in *question* mode, opened from a "Needs you" alert |
| Reassign (inspector, alerts) | Popover with an agent picker (AgentRow list, idle first) |
| Edit limits (Costs), pricing table, local model picker | 680 px dialogs with DS fields and table |
| Preview compiled prompt | 1080 px dialog, mono read-only text |
| Add a document (Library), attach references (Kickoff) | Tauri file dialog, then import into `docs/` (references in `docs/references/`) |
| Review the diff (Delivered) | CodeMirror 6 merge view of the integration branch against its base |
| Workspace folder is not a Git repo | Onboarding step-2 check fails with an "Initialize Git here" action |
| Daemon disconnected / reconnecting | Inline notice banner under the top bar |
| MCP servers | New Settings section (P4.4), in the same row pattern |
| Dark theme for screens other than Main, and phone-width layouts | Token swap plus the reflow rules in DS-Layout, checked in P5.5 |
| Loading, empty and error states per screen | DS empty state ("Nothing needs you") and skeleton rows |

---

## 2. Conflicts and gaps: decisions

Each row becomes an ADR in `docs/adr/` during P0.5. Rows marked **Ask** are in §8.

| # | Topic | Docs say | Design says | Decision |
|---|---|---|---|---|
| D1 | Board columns | `technical_prd` §8.2: 4 columns | 6 columns (matches `business_prd` FR-3.1) | **6 columns** |
| D2 | Task status `BLOCKED` | Used by tech PRD §4.3, security spec §6.1 and TC-ROUTE-02, but missing from the SQL `CHECK` | Blocked column | Add `BLOCKED` to `tasks.status` |
| D3 | Waiting agent states | `WAITING_FOR_PEER` (prompts doc), `WAITING_SLOT` (security spec); missing from `agents.state` | "Waiting" covers three engine states | Add `WAITING_FOR_PEER`, `WAITING_SLOT` and `PAUSED_HITL` to `agents.state` |
| D4 | Handoff types | SQL `CHECK` has 5 fixed types; prompts doc adds `SECURITY_SIGNED_OFF`, `REWORK_REQUESTED` and user-defined types | Custom handoff types ("Sent as …") | `handoff_type` becomes open `TEXT`; full packet stored as JSON |
| D5 | Roles | SQL comment lists 7 roles; prompts doc says "zero hardcoded role lock-in" | Free role keys (`SECURITY_AUDITOR`, `TECH_WRITER`, …) | `agents.role` holds a free-form `role_key`; starter roles are templates |
| D6 | Floor projection | Top-down 32 px tile engine (tech PRD §8.3, floor kit) | Main uses the **isometric** Office-Iso; a top-down Floor component exists but is unused | Logical top-down tile grid (for A*, desks and wings) rendered **isometrically**. Plan view is optional (P3.11). **Ask** |
| D7 | Office growth | "Wings past 6, 12, 18" (tech PRD, floor kit); "past 12" (Hire step 1) | Office-Iso draws 8 desks in the base room plus 2 east-wing slots | Capacity per wing is a constant in the layout generator. Default: follow the drawing (8 base desks, then wings). **Ask** |
| D8 | Who runs A* | Tech PRD repo layout and §8.3 put pathfinding in the client; `AgentWalkTriggered` carries `path_nodes` | — | A* runs in the client (`office-canvas/pathfinding`); `path_nodes` stays as an optional daemon hint for future mobile clients |
| D9 | Git model for parallel agents | One branch per task **and** shared-file advisory leases with co-working (TC-LOCK-01, `CO_WORK_SYNC`) | Onboarding: "They work on `ai-office/task-saas` and one short branch per task" | One **integration worktree** (a `git worktree` on `ai-office/<slug>`, outside your own checkout) shared by all agents, so leases work as specified. Task branches `ai-office/task-<n>` are written by the engine from each task's file set; snapshots use a temporary index. Settled by spike S5 |
| D10 | Worker transport | SharedWorker owns "Local IPC (socket / named pipe) or authenticated local WebSocket" | — | Browsers cannot open sockets or pipes and the Tauri JS API is not available inside web workers, so the daemon serves a **loopback WebSocket** with a per-launch token. The socket / pipe is the control channel |
| D11 | Tap-on-shoulder command | `InterruptAgent { agent_id, directive }` in one step | Tap pauses first, you chat, then Resume with a scope | `InterruptAgent { agent_id, directive? }` plus a new `ResumeAgent { agent_id, directive, scope }` |
| D12 | Approval gates | `ApproveGate { task_id }` resolves `PAUSED_HITL` gates; routes have `require_human_gate` | Project gates: after requirements / after blueprint / before delivery | Gates are DAG nodes of kind `GATE`, waiting in `PAUSED_HITL`. Project gates and route gates both create them |
| D13 | RAM targets | Combined: < 220 MB (NFR), < 150 MB (Phase 3 exit); daemon < 25 MB; client < 55 MB | — | The QA SLA table governs releases (daemon ≤ 22, client ≤ 50, combined ≤ 180 MB pass). Others are tracked as stretch |
| D14 | Client RAM measurement | ≤ 50 MB idle client | — | WebView2 and WKWebView run several processes, so spike S1 defines what is measured (process tree vs main process) before the gate is enforced |
| D15 | Fonts | "No telemetry … other than LLM endpoints" | Artboards load Google Fonts | Self-host the three typefaces (woff2) |
| D16 | Agent progress | Not in the protocol | "Step 4 of 6", progress bar, "3 of 5 criteria met", Reasoning steps | New built-in tool `report_progress` in the protocol envelope (§4.4) |
| D17 | Missing commands | `UpdateBudgetLimit` appears only in the QA doc | Pause all, bench / resume, rollback, approvals, presets, settings, … | Protocol v1 adds the commands in §4.2 |
| D18 | Where data lives | `~/.virtual-office/` (tech PRD §9); `.virtual-office/office.db` inside the workspace (SEC-FS-03) | Settings: "Office data `~/.virtual-office`" | Global DB in `~/.virtual-office/office.db`. The per-workspace `.virtual-office/` holds the code index and worktree and is added to `.git/info/exclude`. The sandbox hides both |
| D19 | Closing the window | "Closing the GUI terminates only the thin client" | "Keep working after I close the window … you get a notification" | Closing the window destroys the webview; a tiny tray process stays to relay notifications. **Ask** |
| D20 | Night palette | DS-Color dark tokens (`#0F1115`, `#16181D`) | Main-Night uses deeper values (`#0B0D11`, `#14171D`) | App chrome uses DS-Color dark tokens; the floor stage keeps its own night palette |
| D21 | Vector store | `technical_prd` §6.2: LanceDB in `.virtual-office/lancedb/` | — | **sqlite-vec** in `<workspace>/.virtual-office/index.db` (spike S4; owner decision 2026-11-30; ADR-0024). Embeddings: a configured provider endpoint first, the local model as an option |

**Out of scope for v1** (`business_prd` §7): multi-human offices, voice calls and automated production deployment. This plan builds none of them. The delivery screen says "Deploying stays with you", and the Settings "Phone companion" row stays disabled.

---

## 3. Stack and repository

### 3.1 Fixed by the docs

| Layer | Technology |
|---|---|
| Core daemon | Rust workspace; `tokio` (event bus `tokio::sync::broadcast`, `tokio_util::sync::CancellationToken`) |
| LLM client | `reqwest` with HTTP/2 and SSE; adapters for OpenRouter / OpenAI-compatible, Anthropic Messages (`cache_control`), Ollama / llama.cpp |
| Persistence | SQLite in WAL mode (`journal_mode=WAL`, `synchronous=NORMAL`, `busy_timeout=5000`) |
| Vector memory | `sqlite-vec` (replaces LanceDB: D21, ADR-0024), `notify`, `tree-sitter`. Embeddings from a configured provider endpoint first, or local `bge-small-en-v1.5` in a helper process |
| Sandbox | Wasmtime with WASI Preview 2 (preopened dir, fuel, 64 MB memory); Docker / Podman tier; OS-restricted subprocess tier (`setsid` / Job Objects) |
| Command policy | Our own fail-closed shell-subset parser (ADR-0029, replacing `brush-parser` / `shlex`); Aho-Corasick and regex secret scrubber |
| Secrets | `keyring` (macOS Keychain, Windows Credential Manager) |
| External tools | MCP client (stdio and HTTP/SSE) |
| Wire format | MessagePack (binary) and JSON (debug) |
| Client | Tauri v2, SolidJS (signals), PixiJS v8 (WebGL2 first, WebGPU optional: ADR-0028), CodeMirror 6, SharedWorker |
| Tests and CI | `cargo test --workspace`, `MockLlmServer`, Playwright, Tauri WebDriver, CDP tracing, `cargo clippy -D warnings`, `tsc --noEmit`, GitHub Actions on macOS and Windows |
| Delivery | `.dmg` (macOS, Apple Silicon and Intel) and `.msi` (Windows x64 and ARM64) |

### 3.2 Gap-fill choices (the docs leave these open)

| Need | Choice | Why |
|---|---|---|
| SQLite driver | `rusqlite` (bundled) + `rusqlite_migration`; one writer thread and a small read pool | Zero external dependency, synchronous speed for p99 ≤ 1.5 ms |
| WebSocket server | `axum` (WebSocket upgrade) on `tokio` | Small, `tokio`-native, also serves the health endpoint |
| Rust → TS types | `ts-rs` | Satisfies the CI "schema parity" stage with generated types |
| MessagePack | `rmp-serde` with `to_vec_named`; `@msgpack/msgpack` in the worker | Field names match JSON, so parity tests are simple |
| SSE parsing | `eventsource-stream` | Zero-copy-friendly line parser over the `reqwest` byte stream |
| File lock | `fs4` | `flock` / `LockFileEx` as the tech PRD specifies |
| Path rules | `globset` | Role `writable_paths` / `read_only_paths` |
| Git plumbing | `gix` for everything, including adding the worktree; the `git` CLI is not used (S5, ADR-0010) | One CLI call costs 28 ms on Windows; gix matches `git add` through its filter pipeline |
| Docker API | `bollard` | Docker and Podman sockets, Windows named pipe |
| Process watchdog | `sysinfo`; `nix` (macOS); `windows-sys` Job Objects (Windows): start suspended, assign, resume (S7, ADR-0026) | RSS polling every 1 s, process-group and Job Object kills |
| IDs | ULID internally; per-project display key `TSK-<n>` | The design shows `TSK-111` |
| Front-end build | Vite + TypeScript (strict), pnpm workspace | Tauri v2 Solid template; pnpm 10 is installed |
| Routing | `@solidjs/router` | Route-addressable screens and overlays |
| Drag and drop | `@thisbeyond/solid-dnd` plus a custom keyboard mover | Sprint board |
| Graph layout | `elkjs` (layered, orthogonal edges) in a worker | The Workflow graph uses orthogonal routes |
| Markdown | `micromark` + GFM extension (raw HTML off) | Library and gate deliverables; safe by default |
| Unit tests (web) | Vitest + `@solidjs/testing-library` | Fast; matches Vite |
| Accessibility tests | `@axe-core/playwright` | The design is built for real a11y |
| Build orchestration | `xtask` crate | Builds WASI tools, AOT-compiles `.cwasm`, generates TS types, extracts icons, checks sizes |

Pin exact versions when scaffolding (P0.1) and record them in `docs/adr/0001-stack-versions.md`.

### 3.3 Repository layout

This is the tech PRD §3 layout. **NEW** marks additions.

```text
virtual-ai-office/                  # this folder (E:\Repo\Virtual AI Software Office)
├── Cargo.toml                      # Rust workspace root (edition 2024)
├── rust-toolchain.toml             # NEW: pins 1.97 + wasm32-wasip2 + release targets
├── pnpm-workspace.yaml             # NEW
├── crates/
│   ├── office-protocol/            # wire types, events, commands, envelope, error codes, FloorLayout types
│   ├── office-daemon/              # binary: lifecycle, control socket/pipe, WS server, CLI (serve | run | doctor)
│   ├── office-engine/              # DAG, scheduler, leases, routing, prompt compiler, turn loop, HITL, budget, floor layout
│   ├── office-scrum/               # 2-second rules, alerts, projections, standup, DECISION_LOG writer
│   ├── office-llm/                 # providers, SSE, retries/fallback, token & cost accounting, keychain
│   ├── office-sandbox/             # Wasmtime host, policy, command parser, subprocess jail, Docker, redaction, git safety
│   ├── office-mcp/                 # MCP client (stdio + HTTP/SSE)
│   ├── office-db/                  # SQLite WAL repositories + migrations; code index (sqlite-vec, ADR-0024)
│   └── office-testkit/             # NEW: MockLlmServer, scenario player, fixtures (golden "SaaS MVP" story)
├── wasm-tools/                     # separate cargo workspace, target wasm32-wasip2
│   ├── tool-fs/
│   ├── tool-ast/
│   └── tool-git/
├── xtask/                          # NEW: build-wasm, precompile, gen-ts, extract-icons, size-check
├── apps/
│   └── desktop-client/
│       ├── src-tauri/              # Tauri v2 shell (workspace member): daemon spawn/attach, tray, plugins, CSP
│       └── src/
│           ├── workers/            # SharedWorker: WS, msgpack, normalized store, ring buffers, RPC
│           ├── office-canvas/      # PixiJS v8: engine, projection, scene builders, pathfinding, overlay
│           ├── stores/             # Solid stores synced from the worker
│           ├── components/
│           │   ├── ui/             # NEW: DS-Components primitives
│           │   ├── product/        # NEW: DS-Product pieces
│           │   └── shell/          # NEW: TopBar, overlay host, toasts, connection banner
│           ├── screens/            # NEW: onboarding, desk, gate, office, board, library, costs, team, settings, hire, delivered
│           ├── design/             # NEW: tokens.css, fonts/, icons.ts, status.ts
│           ├── protocol/generated/ # NEW: ts-rs output (do not edit)
│           └── lib/                # NEW: format (money, time, tokens), a11y helpers
├── design/                         # NEW: exported canvas source (34 .dc.html + canvas.json), read-only reference
└── docs/                           # the specs, this plan, adr/, budget-ledger.md
```

**Formatting rules from the design** (in `lib/format.ts`):

- Money: `$1.42`, with 3 decimals below one cent (`$0.002`).
- Clock times: `14:10`; ledger times `14:10:05`; elapsed `06:12` (mm:ss).
- Durations: `18 min`, `~34 min`.
- Tokens: `24,180 in · 16,500 cached · 1,240 out`.
- Task IDs: `TSK-111`.
- Every number is rendered in mono.

---

## 4. Data and protocol contract v1

### 4.1 Schema v1: amendments to `technical_prd.md` §6.1

Schema v1 is a fresh baseline, so these changes are folded into the `CREATE TABLE` statements. SQLite cannot `ALTER` a `CHECK`.

```sql
-- projects: add a draft state, slug and pipeline phase
status TEXT NOT NULL CHECK(status IN ('DRAFT','ACTIVE','PAUSED','COMPLETED','ARCHIVED')),
slug TEXT NOT NULL,                      -- ai-office/<slug>
brief TEXT NOT NULL DEFAULT '',
phase TEXT NOT NULL DEFAULT 'DISCOVERY', -- DISCOVERY | BLUEPRINT | BUILD | VERIFY | DELIVER

-- agents: free role key, more states, revisions, identity
role TEXT NOT NULL,                      -- role_key, free-form (D5)
title TEXT NOT NULL,                     -- "Security & Auth Lead"
category_tag TEXT,                       -- "Engineering / Security"
avatar_tint TEXT NOT NULL,               -- identity colour; navy reserved for SCRUM_MASTER
state TEXT NOT NULL CHECK(state IN ('IDLE','MOVING','THINKING','CODING','TESTING',
      'WAITING_FOR_PEER','WAITING_SLOT','PAUSED_HITL','BLOCKED','FROZEN')),
frozen_reason TEXT CHECK(frozen_reason IN ('BENCHED','BUDGET_CAP','DISK_LOW')),
is_fixed INTEGER NOT NULL DEFAULT 0,     -- Scrum Master: cannot be benched or dismissed
current_rev INTEGER NOT NULL,            -- points into agent_prompt_revisions
dismissed_at INTEGER,

-- tasks: BLOCKED, gates, phase, display key, ordering, progress
seq INTEGER NOT NULL,                    -- TSK-<seq>; UNIQUE(project_id, seq)
kind TEXT NOT NULL DEFAULT 'WORK' CHECK(kind IN ('WORK','GATE')),
phase TEXT NOT NULL,
status TEXT NOT NULL CHECK(status IN ('BACKLOG','READY','ASSIGNED','EXECUTING','PAUSED_HITL',
      'IN_REVIEW','REJECTED_REWORK','BLOCKED','DONE')),
previous_sender_id TEXT REFERENCES agents(id),   -- $PREVIOUS_SENDER
board_rank TEXT NOT NULL,                -- fractional index for drag-to-reprioritize
progress_json TEXT,                      -- {steps:[…], current, label} from report_progress
-- acceptance_criteria_json gains per-criterion status: [{id, text, status}]

-- handoffs: open type + full packet
handoff_type TEXT NOT NULL,              -- no CHECK (D4)
route_condition TEXT NOT NULL,
packet_json TEXT NOT NULL,               -- HandoffPacket incl. evidence, defect_report, open questions

-- token_ledger: link to turns and purpose
turn_id TEXT, purpose TEXT NOT NULL DEFAULT 'TURN',  -- TURN | CONSULT | STANDUP | PRECHECK | EMBEDDING
is_fallback INTEGER NOT NULL DEFAULT 0,
```

**New tables:**

| Table | Purpose (design / doc source) |
|---|---|
| `agent_prompt_revisions(agent_id, rev, blueprint_json, note, source, created_at)` | Immutable `AgentBlueprint` snapshots: prompt, LLM config, topology, capabilities (prompts doc §7.1; Inspector version history; TC-UI-03) |
| `project_settings(project_id, gates_json, budget_daily_usd, warn_pct, max_rework_cycles, merge_after_qa, snapshot_each_turn, …)` | Kickoff gates and caps, Settings |
| `app_settings(key, value_json)` | Concurrency (streams 1–8, runners 1–4), sandbox, retention, background mode, theme |
| `providers(id, kind, base_url, key_ref, status, last_tested_at)` | Onboarding step 1, Settings providers (the key itself stays in the keychain) |
| `model_pricing(model_id, provider, input_per_mtok, cached_per_mtok, output_per_mtok, updated_at)` | "Updatable local pricing table" |
| `command_policy(tier, pattern, locked, source)` | Allow / ask / deny lists (Settings, Hire step 5) |
| `standing_permissions(project_id, role_key, kind, pattern)` | "Always allow installs for Frontend on this project" |
| `approvals(id, project_id, task_id, agent_id, kind, payload_json, status, resolution_json, created_at, resolved_at)` | Install / delete requests, gates, questions, per-task cap asks |
| `alerts(id, project_id, severity, alert_type, title, message, actions_json, task_id, agent_id, status, dedupe_key, created_at, resolved_at)` | Persisted `ScrumAlert`s |
| `events(seq INTEGER PRIMARY KEY AUTOINCREMENT, project_id, ts, kind, actor, payload_json)` | Activity feed, History, standup input, DECISION_LOG, WebSocket replay |
| `turns(id, task_id, agent_id, model_id, started_at, ended_at, snapshot_tree, files_json, outcome, cost_usd)` | "Files in this turn", "Snapshot 4f9c2e1", "Undo last turn" |
| `directives(id, agent_id, task_id, text, scope, created_rev, created_at)` | Tap-on-shoulder (task-only or permanent rule) |
| `consults(id, from_agent_id, to_agent_id, task_id, question, answer, asked_at, answered_at, cost_usd)` | Consult bubble, "Last consult" card |
| `wiki_docs(id, project_id, path, title, group_key, pinned, status_kind, owner_agent_id, current_rev)` | Library and pinned docs |
| `wiki_revisions(doc_id, rev_label, note, author_id, content_sha, created_at)` | Library revisions and version picker |
| `doc_reads(doc_id, agent_id, reason, at)` | "Read into context" |
| `tool_logs(id, turn_id, tool, stdout, stderr, exit_code, created_at)` | Raw tool output (redacted, vacuumed after 7 days) |

### 4.2 Wire protocol v1 additions (`technical_prd.md` §7)

**Envelope:** `{ v: 1, seq, project_id, ts, event }`. A `Batch { events[] }` frame carries 16 ms coalesced chunks.

**Handshake:** the client sends `Hello { token, client, protocol, last_seen_seq? }`. The daemon answers `Welcome { daemon_version, protocol }`, then either replays events or sends an `OfficeSnapshot`.

**ServerEvent, added:**

- `ProjectPhaseChanged`, `TaskUpdated` (progress, criteria, rank, priority), `AgentUpdated` (hire, edit, bench, dismiss, desk), `DeskLayoutChanged`
- `HandoffDelivered` (burst effect), `ConsultStarted` / `ConsultAnswered`
- `ApprovalRequested` / `ApprovalResolved`, `AlertResolved`, `LeaseChanged`
- `TurnStarted` / `TurnFinished` (snapshot, files, cost), `ProgressUpdated`
- `WikiDocUpdated`, `DocRead`, `LedgerEntry`
- `SandboxStatus` (runners busy / max, Docker), `ProviderStatus`, `DaemonStatus` (uptime, RSS), `StandupReady`
- `CommandAck { request_id, ok, error }`

**ClientCommand, added:**

| Area | Commands |
|---|---|
| Projects | `CreateProject`, `SaveDraft`, `StartProject` (extends `SubmitProjectPrompt` with name, gates, daily cap, attachments), `SwitchProject`, `ArchiveProject` |
| Budget | `UpdateBudgetLimit { new_limit_usd, resume_all, warn_again }` (QA doc), `SetDailyCap` |
| Office | `PauseAll`, `ResumeAll` |
| Agents | `UpdateAgentBlueprint`, `RollbackAgentRevision`, `ResumeAgent { agent_id, directive?, scope }` (D11), `ReassignTask`, `UndoLastTurn`, `DiscardTurnAndReassign`. `FireOrFreezeAgent` gains `RESUME` |
| Tasks | `ReorderTask { task_id, before?, after? }`, `SetTaskPriority` |
| Decisions | `ResolveApproval { approval_id, decision: APPROVE_ONCE \| APPROVE_ALWAYS \| DENY \| ANSWER, text? }`, `DismissAlert`; `ApproveGate` gains `append_to_doc` |
| Scrum | `RequestStandup` |
| Library | `PinDoc`, `AddDoc` |
| Team | `ExportTeamPreset`, `ImportTeamPreset` (`.office-team.json`) |
| Settings | `UpdateSettings`, `SaveProviderKey` (sent once to the daemon, which stores it in the keychain), `TestProvider`, `UpdatePricing` |
| Queries | `GetTaskHistory`, `GetTurnFiles`, `GetDoc { rev }`, `GetLedgerPage`, `GetCompiledPrompt`, `EstimateCost`, `ValidateTopology` |

**Error codes:** `ERR_SANDBOX_VIOLATION`, `ERR_CYCLIC_DEPENDENCY`, `ERR_BUDGET_FROZEN`, `ERR_ILLEGAL_TRANSITION`, `ERR_LEASE_TIMEOUT`, `ERR_PROVIDER_UNAVAILABLE`, `ERR_UNAUTHORIZED`.

### 4.3 Transport and authentication (D10)

- **Control channel:** `~/.virtual-office/run/office.sock` on macOS, `\\.\pipe\virtual-office-daemon` on Windows. Carries health, version, shutdown and endpoint discovery (tech PRD §4.1).
- **Data channel:** `ws://127.0.0.1:<random port>/v1`, bound to loopback only. A per-launch token is written to `~/.virtual-office/run/endpoint.json` (readable by your user only). The first frame must be `Hello{token}`, and the daemon checks the `Origin` header against an allowlist (`tauri://localhost`, `http(s)://tauri.localhost`). Binary frames are MessagePack; text frames are JSON when the debug flag is on.
- **Replay:** the daemon keeps the last 500 events per project in memory, backed by the `events` table. A gap of 500 or fewer is replayed; a larger gap gets a fresh snapshot (TC-WIRE-01/02).
- **Coalescing:** `TokenStreamChunk` frames go out in 16 ms micro-batches, at most 60 envelopes per second per channel (TC-WIRE-03).

### 4.4 Built-in tools in the protocol envelope (prompt layer 1)

| Tool | Backed by | Notes |
|---|---|---|
| `fs_read`, `fs_write`, `fs_patch`, `fs_list` | `tool-fs` (WASI) | Host policy runs first; WASI preopen is the second wall |
| `ast_search`, `ast_symbols` | `tool-ast` (WASI) | tree-sitter grammars |
| `git_diff`, `git_status` | `tool-git` / host | Commits and branches belong to the engine, not the agent |
| `sandbox_exec(command)` | office-sandbox | Command policy; gated commands raise approvals |
| `wiki_read`, `wiki_write` | engine + wiki | Writes create a revision and notify co-workers (`CO_WORK_SYNC`) |
| `code_search(query)` | Vector index (Phase 4, ADR-0024) | Top-K structural chunks |
| `consult_colleague(target_role, question)` | engine | `WAITING_FOR_PEER`, no rework penalty |
| `report_progress(steps, current, criteria)` | engine | **New** (D16): powers progress bars, criteria and the Reasoning tab |
| `ask_ceo(question)` | approvals | **New**: the analyst's clarifying questions become "Needs you" alerts |
| `submit_handoff(packet)` | engine | JSON-schema-validated `HandoffPacket` (up to 3 self-correction retries). A JSON footer is the fallback for models without tool calling |
| `mcp_<server>_<tool>` | office-mcp (Phase 4) | Attached per role |

### 4.5 Floor layout model

`office-engine::floor::layout(employee_count, wing_capacity) -> FloorLayout` returns:

- `tiles_w`, `tiles_h` and `zones[]` (CEO office, board, library, base, wings)
- `furniture[]`, `walkable` mask
- `desk_slots[] { id, x, y, wing, facing }`
- `hotspots[]`

The layout travels in `OfficeSnapshot` and `DeskLayoutChanged`. The daemon assigns slots (`agents.desk_x`, `agents.desk_y`) and validates `HireAgent.desk_coords`. The client renders the layout and runs A* on its walkable grid. One source of truth serves every client.

---

## 5. Step-by-step plan

**Critical path:** P0, then P1.1–P1.3 (protocol, DB, transport) and the testkit scenario. After that, **Phase 2 UI work runs in parallel with the rest of Phase 1**, against a daemon that replays the golden scenario (Appendix D). Then P3, P4 and P5.

### Phase 0 — Foundations and de-risking (new)

**P0.1 Bootstrap the monorepo**

- Run `git init` here; rename `Docs/` to `docs/`. Add `.gitignore`, `.gitattributes` (LF) and `rust-toolchain.toml` (1.97, targets `wasm32-wasip2`, `aarch64-pc-windows-msvc`, `x86_64-pc-windows-msvc`, `aarch64-apple-darwin`, `x86_64-apple-darwin`, with clippy and rustfmt).
- Create the Cargo workspace with the 9 crates in §3.3 (8 from the PRD plus testkit) and the `src-tauri` member. Use shared `[workspace.dependencies]` and a release profile with `lto = "fat"`, `codegen-units = 1`, `strip = true`.
- Keep `panic = "unwind"`: a panicking agent task must not kill the daemon, and TC-LOCK-02 needs lease guards to drop.
- Create `wasm-tools/` as its own workspace targeting `wasm32-wasip2`, and the `xtask` crate.
- Scaffold the client with `create-tauri-app` (Solid + TypeScript, pnpm). Turn on TS strict mode. Add `pnpm-workspace.yaml`.
- Windows prerequisites: MSVC Build Tools ("Desktop development with C++") and WebView2 (built into Windows 11). See Appendix C.
- **Done when:** `cargo build --workspace` succeeds and `pnpm tauri dev` opens an empty window on Windows.

**P0.2 CI skeleton (QA doc §8, stage 1)**

- GitHub Actions matrix on `macos-26` (arm64) and `windows-latest` (x64).
- Jobs: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test --workspace`, the wasm-tools build, `pnpm tsc --noEmit`, `vitest`, and a protocol-parity placeholder.
- **Done when:** CI is green on both runners in under 2 minutes for stage 1.

**P0.3 Spikes (time-boxed; each ends with an ADR and numbers in `docs/budget-ledger.md`)**

| Spike | Question | Exit |
|---|---|---|
| S1 Client footprint | Idle RAM and cold start of an empty Tauri + Solid + Pixi window on Windows 11 (WebView2) and macOS (WKWebView); does Pixi pick WebGPU or WebGL2? | Measurement method fixed for the QA SLA rows (D14); first numbers |
| S2 Worker transport | SharedWorker from the app origin on both OSes; WebSocket to `127.0.0.1` (CSP, mixed content, `Origin` values) | Go, or fall back to a dedicated Worker |
| S3 Wasmtime | A WASI P2 component, AOT `.cwasm`, runtime-only Wasmtime (no Cranelift) size; preopen permissions; 50 M fuel exhaustion in under 100 ms; 64 MB limit; tree-sitter (C) built for `wasm32-wasip2` with WASI SDK | Size delta and a working `tool-ast` hello-world |
| S4 Vector memory | LanceDB plus embeddings (`fastembed`/`ort` vs `candle`): size, idle RAM, top-10 latency; `sqlite-vec` as the fallback | Choice that fits the 18 MB installer and 25 MB idle daemon budgets |
| S5 Git | `gix` vs the `git` CLI for adding a worktree, temporary-index `write-tree`, `commit-tree`/`update-ref`, diff, restoring paths from a tree in under 10 ms | ADR for D9 |
| S6 Containers | `bollard` against Docker Desktop (named pipe) and macOS; `--network none`; egress for approved installs through an allowlist proxy | Go / no-go for P4.3 |
| S7 Process jail | Windows Job Object (kill-on-close, memory cap) and macOS `setsid` + `killpg`; kill a 500-process tree in under 1.5 s | SEC-CMD-04 approach |

- **Done when:** every spike has a go / no-go and numbers, and size and RAM budgets are allocated per component.

**P0.4 Design source, tokens and assets**

- Export the canvas to `design/` (34 `.dc.html` + `canvas.json`) as a read-only reference.
- Write `src/design/tokens.css` (Appendix A) with `data-theme="day" | "night"` switching.
- Self-host the fonts as woff2 (Inter 400–700, Space Grotesk 500–700, JetBrains Mono 400–600, Latin subset, `font-display: swap`).
- `xtask extract-icons`: read the path data in DS-Icons and DS-States and generate `src/design/icons.ts` (40 icons, 12 role glyphs with tints, 5 status glyphs), plus the logo mark from TopBar.
- `src/design/status.ts`: visible state, colours per theme, glyph, label, and the engine-state mapping from §1.3.
- **Done when:** a dev-only gallery shows the Color, Type and Icons boards next to the artboards with no visible difference.

**P0.5 ADRs and contracts**

- One ADR per §2 decision. Freeze schema v1 (§4.1) and protocol v1 (§4.2) as drafts.

**P0.6 Golden scenario (`office-testkit`)**

- Script the design's story as a `MockLlmServer` scenario: *Task Management SaaS MVP*, 9 employees, TSK-101 … 118, 13:52 to 14:34, every cost figure.
- Add checkpoints (Appendix D) and playback at 1×, 10× or instant.
- This one fixture drives UI development, visual baselines and deterministic tests.

### Phase 1 — Core daemon and DAG engine (tech PRD Phase 1)

**P1.1 `office-protocol`**

- Entity types: Project, Agent, AgentBlueprint, Task, Dependency, Handoff / HandoffPacket / DefectReport, Alert, Approval, LedgerEntry, Budget, FloorLayout, WikiDoc, Turn.
- Exact engine enums, `ServerEvent` / `ClientCommand` (PRD plus §4.2), envelope, error codes.
- serde for JSON and MessagePack (`#[serde(tag = "type")]`); `ts-rs` export into `src/protocol/generated/`.
- **Tests:** JSON ↔ MessagePack round-trips on fixtures; CI parity (Rust encodes fixtures, TypeScript decodes and deep-compares).

**P1.2 `office-db`**

- `rusqlite` (bundled) with WAL pragmas plus `foreign_keys=ON`; migrations for schema v1.
- A writer actor on its own thread plus a read pool; repositories per aggregate; event append with `seq`; ledger writes; 7-day vacuum of `tool_logs`; `PRAGMA integrity_check` at startup.
- **Tests:** repository tests; criterion benchmark for p99 write ≤ 1.5 ms.

**P1.3 `office-daemon` skeleton**

- Data-directory layout and the `fs4` single-instance lock on `daemon.lock`.
- Control socket / pipe (health, version, shutdown, endpoint); WebSocket server (§4.3).
- Event bus (`broadcast`) feeding persistence, fan-out and Scrum subscribers; replay ring; 16 ms coalescer.
- Graceful shutdown: pause streams at token boundaries, checkpoint the WAL, snapshot the DAG.
- `tracing` with a redaction layer; CLI `office-daemon serve | run --scenario <dir> [--mock | --live] | doctor`.
- **Tests:** TC-WIRE-01, TC-WIRE-02, TC-WIRE-03.

**P1.4 `office-llm`**

- A `Provider` trait that streams text deltas, tool-call deltas, usage and stop reasons.
- OpenRouter / OpenAI-compatible adapter: chat-completions SSE with tools.
- Anthropic Messages adapter: content-block SSE, `tool_use`, `cache_control` breakpoints after prompt layers 1, 2 and 4.
- Ollama adapter (cost 0).
- 30 s first-byte timeout; backoff with jitter at 1 / 2 / 4 s on 429, 502 and 503, then failover to the fallback model (Info alert; ledger `is_fallback`). `CancellationToken` aborts within 25 ms.
- Costs come from the seeded, editable pricing table, cached tokens included, per call, agent and task. Keys go through `keyring` (`apple-native`, `windows-native`); the DB holds only `key_ref`.
- `MockLlmServer` lives in `office-testkit`: scripted tokens and tool calls, latency spikes, HTTP failures.
- **Tests:** adapter contract tests against recorded SSE fixtures; failover unit test (part of CHAOS-02).

**P1.5 `office-sandbox` and `wasm-tools`**

- **Wasmtime host:** component model with WASI P2, AOT `.cwasm` tools, the workspace preopened as `/` with role-based `DirPerms` / `FilePerms`, fuel 50,000,000, 64 MB `StoreLimits`, epoch deadline.
  - Per S3 (ADR-0023): runtime-only Wasmtime in the daemon; Cranelift only in `xtask`. One shared `sandbox_config()` (fuel and epoch on) for precompiling and loading.
  - The fuel budget scales with the tool's input size: `tool-ast` gets 150 M + 6,000 per input byte, because a 10 KB Rust file already needs 86 M (S3). Inputs over 1 MB are refused, because 2.6 MB of TypeScript hits the 64 MB cap.
  - One pre-linked `InstancePre` per tool, and a fresh `Store` per call (0.02 ms).
- **Host policy runs before the guest:**
  - The canonical path must stay inside the workspace.
  - Denylist: `.env`, `.env.*`, `*.pem`, `*.key`, `id_rsa*`, `.git/config`, `.virtual-office/**`, DB files.
  - Role globs via `globset`; symlinks are not followed.
- **wasm-tools:**
  - `tool-fs`: read, write, list, unified-diff patch.
  - `tool-ast`: tree-sitter grammars for TS/TSX/JS, Rust, Python, Go, JSON, CSS and Markdown; symbol extraction and structural search.
  - `tool-git`: diff generation; repository plumbing stays on the host (per S5).
- **Command policy:**
  - Parse with our own fail-closed shell-subset parser (ADR-0029) and classify every simple command against the allow / ask / deny tables (deny is locked).
  - Recurse into pipes, `&&`, `;`, subshells, substitutions and redirects.
  - Gated → `ApprovalRequested` and the task goes to `PAUSED_HITL`. Denied → `ERR_SANDBOX_VIOLATION` plus a Security alert.
- **Tier 3 runner:**
  - `env_clear()` plus safe variables and a temporary `HOME`; working directory = workspace.
  - macOS `setsid` + `killpg`. Windows: a Job Object with kill-on-close, a memory cap and `ActiveProcessLimit = 256`; the process starts suspended, is assigned, then resumed (S7, ADR-0026).
  - 120 s timeout, 1 s RSS watchdog, `max_build_runners = 2` semaphore; output redacted into `tool_logs`.
- **Secret redaction:** Aho-Corasick plus a `RegexSet` (`sk-…`, `Bearer …`, PEM headers, AWS and GitHub tokens). It is streaming-safe: a tail window is held back so a secret split across two chunks is still caught. It runs on stream chunks, tool output and logs.
- **Tests:** SEC-FS-01 … 04, SEC-CMD-01 … 04 on Tier 3, redaction property tests.

**P1.6 Git safety (D9)**

- Integration worktree on `ai-office/<slug>`; task branches `ai-office/task-<n>`; `.virtual-office/` added to `.git/info/exclude`.
- Pre-turn snapshot through a temporary index `write-tree`, stored in `turns.snapshot_tree`.
- `UndoLastTurn` restores the turn's paths from the snapshot.
- The policy blocks `git push`, `git checkout main` and `git reset --hard`.
- **Tests:** rollback restores the exact tree; `main` never moves.

**P1.7 `office-engine`**

- **DAG and state machine:** guarded transitions (illegal ones raise `ERR_ILLEGAL_TRANSITION`), dependency resolution from `BACKLOG` to `READY`, and `GATE` nodes (D12).
- **Scheduler:**
  - Matches `READY` tasks to `IDLE` agents by role, in priority then rank order; honours `auto_accept_from_queue`; supports manual assignment.
  - A `max_active_streams` semaphore (default 4) puts waiting agents in `WAITING_SLOT`.
  - Skips frozen and benched agents and enforces per-task spend caps.
- **File leases:** in-memory `RwLock` lease manager with RAII guards and async yield; emits `LeaseChanged` (TC-LOCK-01, TC-LOCK-02).
- **Routing:**
  - Evaluates `hands_off_to` rules: conditions, `$PREVIOUS_SENDER`, `require_human_gate`, `DONE`.
  - Counts `rework_count`; at `max_rework_cycles` the task goes to `BLOCKED` with a Critical alert and an escalation walk to the CEO desk.
  - Topology validation (`ERR_CYCLIC_DEPENDENCY`) is shared with the hire wizard's live check (TC-DAG-04).
- **Prompt compiler:** 5 layers in a stable order for caching. Layer 3 (colleague roster) is regenerated at every task start, layer 4 holds pinned docs (code chunks join in P4), layer 5 holds the payload, directives and tool output.
- **Turn loop:**
  - Stream, run tool calls through the sandbox, feed results back, repeat until `submit_handoff`.
  - Validate the handoff schema with up to 3 self-corrections; apply `report_progress` updates.
  - `consult_colleague` puts the asker in `WAITING_FOR_PEER`; the peer answers from its own context and keeps its task state (TC-PEER-01).
- **Tap on shoulder:**
  - `InterruptAgent` cancels the stream within 25 ms, rolls back uncommitted partial tool calls, releases leases and moves the agent to `PAUSED_HITL`.
  - `ResumeAgent` injects the directive: scope TASK as a layer-5 override, scope RULE as a new revision that appends to `constraints_and_rules`.
  - A rapid barrage keeps only the latest directive (CHAOS-03).
- **Budget breakers:**
  - 80 % raises a Warning.
  - At 100 %, every `EXECUTING` agent pauses at its next step boundary (`FROZEN` / `BUDGET_CAP`).
  - `UpdateBudgetLimit` resumes work without repeating tool calls (TC-BUDGET-01, TC-BUDGET-02). Daily cap and per-task caps (pause and ask) are supported.
- **Project start:** `StartProject` creates the discovery task (PM analyst). The analyst's plan payload (tasks, roles, dependencies, phases, criteria) is validated and inserted as `TSK-n` tasks, with gates added from the project settings.
- **Mid-flight staffing:** a new hire claims the next `READY` task (TC-DAG-02). A dismissed agent's task returns to `READY` and its leases are released (TC-DAG-03).
- **Recovery:** at startup `EXECUTING` tasks become `READY`, or `PAUSED_HITL` if the worktree is dirty, with a recovery Info alert (CHAOS-01 logic). Under 500 MB free disk, everyone pauses and a Critical alert is raised.
- **Starter templates:** ship the role blueprints from the prompts doc §6, plus the others the hire wizard offers (Security Auditor, DevOps, Technical Writer), as editable JSON / Markdown in `~/.virtual-office/templates/`. Nothing about a role is hardcoded in the binary.
- **Tests:** TC-DAG-01 … 04, TC-LOCK-01/02, TC-ROUTE-01/02, TC-PEER-01, TC-BUDGET-01/02 against `MockLlmServer`.

**P1.8 `office-scrum` rules (pulled forward from Phase 4, because the HUD needs them)**

- A 2-second tick over telemetry, at no token cost:
  - Idle starvation: idle over 30 s while matching `READY` work exists → "Sam suggests".
  - Bottleneck: a role's queue is more than 3× its agent count → Warning with a "hire a clone" action.
  - Failure loop: `rework_count ≥ 2` → Warning; the limit → Critical.
  - Budget thresholds, security events, model fallbacks, recoveries, finished phases.
- Each alert has a dedupe key and a cooldown and resolves itself when its condition clears.
- `DECISION_LOG.md` writer: appends every approval, override and staffing change to `docs/` in the integration worktree.
- Projections: burn rate over the last 10 minutes, time until the soft warning, and a finish-cost range from remaining tasks × cost per task per role.

**P1.9 Floor layout model:** generator, slot allocation on hire, desk validation (§4.5).

**P1.10 Phase 1 exit harness**

- `office-daemon run --scenario fixtures/saas_mvp --mock` reproduces every checkpoint deterministically.
- `--live` with a real provider runs Analyst → Coder → QA, building and testing a small sample app.
- **Done when (tech PRD Phase 1 exit):** that 3-agent pipeline passes, idle daemon RSS is under 25 MB (QA pass ≤ 22 MB), and every Tier 1 TC-* and SEC-* test is green on macOS and Windows.

### Phase 2 — Thin client and Scrum HUD (tech PRD Phase 2)

#### 2A Client platform

**P2.1 Tauri v2 shell (`src-tauri`)**

- Bundle `office-daemon` as a sidecar (`bundle.externalBin`, one per target triple).
- At launch: probe the control socket. If it is absent, spawn the daemon **detached** with `std::process` (Windows `CREATE_NO_WINDOW | DETACHED_PROCESS`, macOS `setsid`) so its lifetime does not depend on the client. Wait for health, read the endpoint and hand it to the webview through a Tauri command.
- Tray: Open office, Pause / resume all, Quit app, Quit service. Closing the window behaves as decided in D19.
- Plugins: dialog (folder picker, preset import and export), notification ("Needs you" while unfocused or closed), opener (workspace, `~/.virtual-office`), single-instance, window-state.
- Security: the strict CSP validated in S1/S2 (ADR-0027), minimal capabilities, no remote content, local fonts. Paint the window in the canvas colour at once: it exists about 50 ms after start, long before WebView2 paints (S1).

**P2.2 SharedWorker data layer (`src/workers`)**

- One SharedWorker owns the WebSocket: `Hello{token, last_seen_seq}`, reconnect with backoff, MessagePack decode.
- It keeps a normalized entity store, fans patches out to ports, and runs RPC (`request_id` → `CommandAck`) with optimistic-UI hooks.
- Ring buffers: 5,000 lines per agent per stream (THOUGHT / CODE). A port that calls `watch(agent_id)` gets that agent's lines flushed at 30 Hz. State transitions are posted immediately.
- Falls back to a dedicated Worker if S2 fails on macOS.
- **Tests:** TC-WIRE-01/02 end to end through the worker; groundwork for TC-UI-01.

**P2.3 Solid app shell (`src/stores`, routing, overlays)**

- One `createStore` per entity map, patched from the worker with `reconcile` / `produce`. Derived selectors: visible state, board column, "needs you" counts, budget state.
- `@solidjs/router` with the routes in §1.1.
- An overlay host driven by search parameters: drawers of 460 / 560 px over a 16 % scrim, dialogs of 680 / 720 / 1080 px over a 42 % scrim. Each traps focus, closes on Esc and returns focus.
- Theme: `data-theme` plus a system option; the floor's lighting toggle drives it. `prefers-reduced-motion` is honoured.
- Toasts (dark, with Undo), a daemon-reconnecting banner, keyboard support without global traps inside inputs.

**P2.4 Design-system components and gallery**

- Every piece on DS-Components and DS-Product, in all states (default, hover, focus, disabled, error) and both themes.
- A dev-only `/__ds` route mirrors the 12 DS boards, with Playwright screenshot and axe tests per component.
- **Done when:** the gallery matches the DS boards at 1440 px in light mode, dark variants are reviewed, and axe reports 0 serious violations.

#### 2B Start a project

**P2.5 Onboarding** (Onboarding artboard)

- First run (no provider or no project) redirects to `/onboarding`. A step list on the left shows done steps as checks.
- **Step 1:** provider choice cards, API key field and "Test connection" (`TestProvider`); keys go to the keychain through the daemon; the local endpoint is probed (Ollama models found).
- **Step 2:** "Choose folder…" (Tauri dialog), then the daemon checks the Git repo and branch, writability and free disk, and shows the check list. A non-Git folder gets "Initialize Git here".
- **Step 3:** team template radios (Full-stack 7, Core five 6, Just the Scrum Master 1, Import preset) with a "Seats on the floor" preview.
- **Step 4:** Docker detection ("Sandbox ready" or restricted-process fallback), the two ask-me switches, the locked "Always blocked" list, a default budget.
- "Open the office" goes to `/desk`.

**P2.6 TopBar and Kickoff** (TopBar, Kickoff)

- **TopBar:**
  - Logo (goes to the office), project switcher (goes to `/desk`), Office / Board / Library / Costs / Team tabs with `aria-current`.
  - Pause / resume all; a 212 px BudgetGauge in all six states; alerts bell with a count badge.
  - "Ask Scrum Master" (briefing), "Hire agent" (wizard), Settings.
  - Day and night palettes; wraps when narrow.
- **Kickoff:**
  - Projects list with status tiles (draft, building, delivered, archived); project name and brief.
  - Budget presets $2 / $5 / $10 / $25 plus a validated custom amount and a daily cap.
  - Violet gate switches (after requirements, after the blueprint by default, before delivery).
  - Crew list with each member's model and a Hire link; "What happens next" with gates marked.
  - "Save draft" creates a `DRAFT` project; "Start project" sends `StartProject` and opens `/office`.

**P2.7 Approval gate** (Approval-Gate)

- Opened from an alert, toast, notification or the pipeline's gate diamond. Header with a mono waiting timer and spend so far.
- Deliverable tabs list the gate's artifacts (author · version · time), each with a renderer:
  - Markdown (micromark + GFM; tables and code), with method chips in endpoint tables.
  - CSS tokens: swatches parsed from custom properties, plus the source.
  - Images and SVG (wireframes).
- Sam's pre-check: rules plus a cheap LLM check, each item "passed" or "needs your call".
- "Unlocks when you approve": downstream tasks grouped by agent.
- Decision note with "Add the note to ARCHITECTURE.md". `ApproveGate` resumes the pipeline; "Send back with note" routes rework to the authors. Both write a DECISION_LOG entry.

#### 2C Run the office

**P2.8 Office floor page** (Main, Main-Night). The stage shows a state-driven placeholder until Phase 3.

- Header and status line. PipelineStrip with phases, gate diamonds and a glow on the current phase; grey when frozen.
- Stage container (radial gradient per theme), HUD (lighting segmented control, zoom − / +), critical toast (top open Critical or Needs-you alert with its CTA), legend.
- **Side panel:**
  - **Inspector**, one layout per kind, with the Main copy patterns: work (task, progress, step, meta, mini live stream with Code / Reasoning and caret, Tap and "Open the full inspector"), error (defect report, Tap, "Hire a senior debugger"), wait, idle ("Sam suggests", "Assign to …", "Pick from the backlog"), paused ("Bring … back" or "Raise the cap"), lead (Scrum Master stats and "Ask Sam for a briefing").
  - **Team:** filter chips All / Idle / Needs you, rows, an empty-filter state, "Manage".
  - **Activity:** live feed, newest first, and a link to alerts.
- Below about 980 px the side panel wraps under the floor.

**P2.9 Desk inspector drawer** (Desk-Inspector)

- **Header:** 46 px avatar with halo; title and role key; a status pill with engine detail ("Working · coding").
- **Chips:** model and tier, fallback, task cost, a ticking elapsed time, branch.
- **Current objective:** acceptance-criteria checklist driven by `report_progress`, "n of m criteria met".
- **Live work tab:** CodeMirror 6, read-only:
  - Line numbers and a language per file extension.
  - Streamed appends via transactions at 30 Hz, added / removed line decorations, an amber caret widget.
  - File tabs with a lease lock and a dirty dot.
  - Footer: "Streaming · tok/s" and "Snapshot \<sha\> taken before this turn".
  - "Files in this turn" with +/− counts and tags (Write lease, New file, Wiki · pinned), plus the last consult.
- **Reasoning tab:** numbered steps (done, current, next) and the latest thought.
- **Prompt & config tab:** current revision sections, version history with "Roll back to vN" (`RollbackAgentRevision`, TC-UI-03), route chips, "Edit prompt" (wizard step 2 in edit mode).
- **History tab:** timeline from events and turns, with costs.
- **Footer:** "Tap shoulder · pause & chat", Reassign (popover), Bench, "Undo last turn" (with confirmation).
- **Tests:** TC-UI-01: stream 10,000 lines across 8 agents while inspecting one; no main-thread task over 16 ms.

**P2.10 Tap on shoulder drawer** (Tap-Shoulder)

- Opening it sends `InterruptAgent`; the notice shows the measured close time from the ack ("closed in 18 ms"), edits on hold, the lease released, budget paused for this desk.
- Chat thread with the design's bubble shapes. The agent's structured reply renders as a change-plan table (Discard / Add / Edit / Ask you).
- Composer, plus "Remember this as" radio cards: this task only, or a permanent rule that creates revision vN+1.
- Actions: Resume (`ResumeAgent`), "Back to inspector", "Discard turn & reassign".
- The same drawer in *question* mode answers `ask_ceo` questions (gap §1.6).

**P2.11 Alerts and approvals drawer** (Alerts)

- Tabs All / Needs you / Security with counts.
- Card types:
  - Critical failure loop: defect block, Tap, "Hire a Senior Debugger", Reassign.
  - Needs-you install request: command, "Always allow installs for \<role\> on this project" (standing permission), Approve once / Deny.
  - Warning bottleneck: hire suggestion, Dismiss.
  - Security block: struck-through command, error code, link to the policy.
  - Info fallback; Info idle agent with an assign action.
- Footer "Sam checks the floor every 2 s · 0 tokens" and an "Alert rules" link. Empty state: "Nothing needs you".

**P2.12 Sprint board** (Kanban)

- Toolbar: Board | Graph toggle, role and priority filters, search, "Status briefing".
- Advisories row (top three open board-relevant alerts).
- Six columns (216 px minimum, horizontal scroll). TaskCard variants: priority chip, tag, owner ring, ticking time, cost, deep link.
- **Drag and drop:**
  - Reorder within a column (`ReorderTask`, fractional rank).
  - Move only along legal transitions; Done cannot be a drop target.
  - Drop on an idle agent in the Team list or on the floor (`AssignTaskManually`).
  - Keyboard: focus a card, press Space, move with the arrows, press Space to drop. Cards move with 220 ms motion.

**P2.13 Status briefing dialog** (Standup)

- `RequestStandup` asks office-scrum to summarise the event log, ledger and blockers with Sam's cheap model.
- Stat tiles: spent with a meter; burn rate per hour and the highest spender; projected range with an "inside the cap" note.
- Completed and In progress lists; up to three recommended next steps, each with an action.
- Footer: model and cost line, "Copy summary", Done. A loading skeleton; the last briefing is cached.

#### 2D Hire and govern

**P2.14 Hire wizard** (Hire-Identity, Hire-Prompt, Hire-Routing, Hire-Model, Hire-Tools)

- **Frame:** 1080 px dialog; numbered step nav; draft autosave ("Draft saved hh:mm · nothing is spent until the desk is filled"); "Save as template"; Back / Next; finally "Hire \<name\>".
- **Step 1, identity and desk:**
  - Template chips that prefill later steps; name, job title, role key (mono, uppercase, unique per project), group.
  - Eight-tint avatar picker (navy reserved for the Scrum Master).
  - Seat picker driven by `FloorLayout` (taken seats as tokens, open seats dashed, coordinates); a desk preview.
- **Step 2, prompt and duties:**
  - Three textareas (mission and persona, step-by-step duties, constraints and rules); "Import .md"; history (disabled for a new hire).
  - "How every turn is assembled" with the five layers and their Cached / Live tags; "Preview the compiled prompt" (`GetCompiledPrompt`).
- **Step 3, collaboration and routing:**
  - Receives-from rows (who + trigger); consults rows (colleague + mode + shared-file globs).
  - Hands-off rows: condition → target, including "Back to the sender" (`$PREVIOUS_SENDER`); a violet "Ask me first" switch (`require_human_gate`); the handoff type.
  - Insertion helper ("Put Sara between Backend and QA") rewires the upstream agent's route.
  - Route preview; live `ValidateTopology` (green notice or `ERR_CYCLIC_DEPENDENCY`); a layer-3 preview for the affected colleague.
- **Step 4, model and cost:**
  - Tier cards that set primary and fallback models; model selects fed by the pricing table and available providers.
  - Temperature slider with a word (≤ 0.3 focused, ≤ 0.7 balanced, otherwise creative); max tokens; per-task cap; cache switch.
  - Per-review estimate (`EstimateCost`), tier bars and the project budget block.
- **Step 5, tools and permissions:**
  - Tool cards (`fs_read`, `fs_write`, `ast_search`, `git_diff`, `terminal_test`, `browser_preview`, `wiki_write`, and `mcp_*` from P4).
  - Folder-access table with None / Read / Read & write segments and the locked "Always hidden" row.
  - Behaviour switches, a command-policy summary and the "Ready to hire" list.
- **Submit:** `HireAgent` with the blueprint; the desk spawns (P3.8) and a toast offers Undo.
- **Edit mode:** the same wizard edits existing agents (from Team and Inspector) through `UpdateAgentBlueprint`, which creates a new revision.

**P2.15 Team roster** (Team)

- Roster | Workflow toggle; summary line; "Import preset" and "Export team" (`.office-team.json`); "Hire agent".
- Sam's banner: "Hire a clone of \<name\>" prefills the wizard from that agent's blueprint.
- Table (1120 px minimum, scrolls) with Inspect, Edit, Bench / Resume and Dismiss. Dismiss opens an inline confirmation row with the engine's consequence text. The Scrum Master row is fixed.
- Preset cards with Export / Apply.

**P2.16 Workflow graph** (Workflow)

- Nodes (brief, agents, gates, Done) and a Scrum lane come from the current revisions' topology; `elkjs` lays them out left to right with orthogonal edges.
- Edge styles: handoff solid, rework dashed ("rework → sender"), consult dotted blue, gates as violet nodes. Every edge has an accessible label, as in the design.
- Validity pill; "Edit routing" opens wizard step 3.

**P2.17 Costs and budget, and the budget-cap dialog** (Budget, Budget-Frozen)

- **Costs page:**
  - Tiles: spent, burn rate (last 10 minutes, n agents streaming), projected range, soft-warning ETA.
  - SVG spend chart: cumulative ledger, warning and cap lines, a flat "Gate" annotation, hover crosshair with an `aria-live` tooltip.
  - Bars by employee (hover shows the share) and by model; a by-task table (status pill, rework in red at 3 or more).
  - Circuit breakers with "Edit limits"; a live ledger list; "Export ledger CSV".
- **Budget-cap dialog:**
  - Opens by itself on freeze and from "Raise the cap".
  - Tasks on hold, each with where it stopped (from turn state); raise options with Sam's projection; resume and warn-again checkboxes; where the money went.
  - The CTA label follows the chosen option and sends `UpdateBudgetLimit`.

**P2.18 Settings** (Settings)

- Eight anchored sections bound to app and project settings:
  - Providers: Test / Connect; key change through the keychain; local-model picker and pricing editor (gaps).
  - Concurrency steppers (1–8 streams, 1–4 runners); sandbox, reflecting Docker detection.
  - Editable allow and ask policy cards, with the deny list locked; git safety; loops and recovery.
  - Data and privacy (show folder, redaction switch, retention).
  - Background office (keep-working switch, service uptime and RSS, Quit service, phone companion disabled).

**P2.19 Library** (Library, document side)

- Groups (Pinned for every agent / Design / Decisions); items with icon tile, mono name, "version · author · time" and a Draft chip.
- Viewer: path, title, status pill, version select (`GetDoc`), Pin toggle (`PinDoc`), "Open in workspace". Markdown body with a 760 px measure.
- Aside: "Read into context", Revisions. The code-index card is filled in P4.1. "Add a document" is a gap (§1.6).

**P2.20 Project delivered** (Complete)

- Appears when the project reaches `COMPLETED`.
- Hero: delivered time, branch, Open the workspace, Review the diff (merge view), Start the next project.
- KPI tiles are the business PRD KPIs: total cost, time to first working build, tasks done without your help, cost per user story.
- Verification list from QA turn evidence; outputs; cost by employee; the "How it went" timeline with gates; open questions from the final handoffs.

**Phase 2 done when:**

- Tech PRD Phase 2 exit: one-click launch; hire and freeze agents; inspect live streaming code; interrupt an agent mid-task.
- All 22 screens run on real daemon state (the canvas is still a placeholder).
- TC-WIRE-*, TC-UI-01 and TC-UI-03 are green.
- Visual baselines are approved for every artboard state in Appendix D.

### Phase 3 — 2D office canvas (tech PRD Phase 3)

**P3.1 Renderer bootstrap**

- `Application.init({ preference: 'webgl', antialias: true, resolution: devicePixelRatio, autoDensity: true })` (ADR-0028: WebGL initialises in 64 ms against 575 ms for WebGPU in WebView2). `ticker.maxFPS = 60`; render on demand while idle.
- An isolated container outside Solid's render path; resize observer; context-loss recovery; clean dispose.

**P3.2 World and camera**

- The logical tile grid comes from `FloorLayout`; isometric projection uses the Office-Iso constants (one tile = 72 × 36 world px).
- Zoom: preset steps 1 / 1.12 / 1.25 for the buttons, smooth wheel and pinch (clamped, for example 0.5–1.5), and fit-to-floor; drag to pan.
- A world-to-screen helper for overlays; polygon hit tests for desks and agents.

**P3.3 Static scene: a port of the Office-Iso builders**

- Slab and grid, walls, windows and skyline (lit windows at night), sunlight patches.
- Board wall bound to live column counts; sandbox racks whose LEDs follow `SandboxStatus`; plants; CEO glass office; shelves, table, sofa, lamp.
- Built with `Graphics` (`poly`, `ellipse`, `roundRect`) in a render group. Static layers are cached as textures and rebuilt only when the layout or theme changes.

**P3.4 Desks and people**

- Desk states: screen colour, glow and lines; paper stack = queued tasks; mug when idle; error beacon; 0.72 dim when paused.
- Seated, standing and walking people: shirt derived from the identity tint; skin, hair and style from a small sprite catalogue (`avatar_config.sprite_id` in the prompts doc).
- Halos and the dashed selection ring; depth sorting by `k`.
- Glows use pre-baked radial textures, never per-frame blur filters.

**P3.5 Day and night:** both palettes ported verbatim from the Office-Iso `C` objects; switching rebuilds the cached layers once.

**P3.6 DOM overlay layer**

- Solid components positioned in world space inside one container whose CSS transform mirrors the camera, so the camera costs one style write per frame.
- Name tags are buttons: status glyph; "Name · Role" when selected; "Mia → Ravi" while walking; aria-label "Name, Role, state. Show in the inspector".
- Hotspot chips; dashed "+ Hire" chips on open desks; the consult bubble and its dotted link.
- Level of detail: tags under 75 % zoom become tokens, under 50 % dots. Keyboard focus follows desk reading order.

**P3.7 Movement**

- Client-side A* (`office-canvas/pathfinding`) on the walkable grid with deterministic tie-breaking and a time-space reservation table, so two walkers never share a tile.
- `AgentWalkTriggered`: walk at 1 tile per 280 ms carrying the packet, coloured by handoff type (bug report `#E5484D`). Dotted 2.5 px route, arrival chevron, a 400 ms four-speck burst, a pause at the desk, then the walk home. Escalations walk to the CEO desk.
- Reduced motion replaces the walk with a fade at the destination.
- **Tests:** TC-UI-02: 12 simultaneous walkers on a 32 × 24 grid, zero collisions, at least 58 FPS on integrated GPUs.

**P3.8 Growth:** a new desk fades and scales in on hire; open desks per wing; wing expansion by the D7 rule; the camera refits.

**P3.9 Signals:** working pulse every 1.6 s; the beacon blinks three times, then holds a steady halo (never more than 3 flashes a second); rack LEDs. One ticker drives them all, and the canvas renders on demand when nothing animates.

**P3.10 Performance and telemetry**

- Frame-time histogram (CDP plus in-app counters) exported for CI; texture memory budget; pooling for walkers and specks; a 16-agent, 3-wing stress scene.
- **Done when (tech PRD Phase 3 exit):** a locked 60 FPS with 8 agents streaming and combined RAM under 150 MB. The release gate is the QA table (≤ 180 MB pass).

**P3.11 (optional) Plan view:** the top-down Floor component (32 px tiles, zones, 128 × 64 desks, 46 px avatars) as a toggle or low-power mode, on the same world model.

### Phase 4 — Scrum intelligence and MCP (tech PRD Phase 4)

**P4.1 Code index**

- `notify` watches the integration worktree. tree-sitter chunks code by function, class or module.
- Embeddings (ADR-0024), in this order:
  1. A configured OpenAI-compatible embeddings endpoint (OpenAI, Ollama, …).
  2. Local `bge-small-en-v1.5` as an opt-in, downloaded on first use and run in a short-lived `office-indexer` helper process, never inside the daemon.
  3. Neither: symbol and text search only, and the Library card says embeddings are off.
- Vectors in `sqlite-vec` in `<workspace>/.virtual-office/index.db` (D21), re-indexed incrementally. Each chunk records its embedding model; a model change re-embeds. Past about 10,000 chunks: binary quantization for a first pass, then exact re-ranking.
- The `code_search` tool feeds the top 10 chunks into layer 4. The Library's code-index card goes live (files, chunks, embedding source, last change, "Up to date") and search covers docs and code.
- **SLA:** top-10 query ≤ 18 ms on a 50k-line repo.

**P4.2 Scrum, advanced**

- Clone recommendations prefill the wizard from the busiest agent; richer projections; phase summaries.
- Gate pre-check rules: field-name consistency, enum mismatches, story-to-endpoint coverage.
- Sam's "rules run without a model" fallback.

**P4.3 Docker / Podman tier**

- `bollard`; detection surfaces in Onboarding step 4 and Settings.
- One ephemeral container per command: `/workspace` mount, `--network none`, 1 GB memory, 2 CPUs, 256 processes.
- Approved installs reach only registry.npmjs.org, crates.io and pypi.org through the allowlist egress.
- **Tests:** SEC-CMD-04 on Tier 2.

**P4.4 `office-mcp`**

- MCP client over stdio and HTTP/SSE; a server registry in a new Settings section.
- Per-role attachment in wizard step 5 (for example `mcp_semgrep`, a Playwright / browser MCP for `browser_preview`, GitHub MCP). Tools are namespaced, outputs redacted, and side-effecting tools ask for approval.
- **Done when (tech PRD Phase 4 exit):** Sam detects bottlenecks on his own, and agents query large codebases through the index without exceeding token budgets.

### Phase 5 — Hardening and release (QA plan)

- **P5.1 Chaos and stress:**
  - Stress A, the 16-agent war room: combined RAM under 250 MB, zero `SQLITE_BUSY`, at least 55 FPS.
  - Stress B, a 24-hour soak: RSS variance under 5 MB, DB under 50 MB, stable file descriptors.
  - CHAOS-01, 02 and 03.
- **P5.2 SLA gates in CI stage 3:** RSS (daemon, client, combined), FPS, long tasks, interrupt latency, WAL p99, vector query, installer size. Builds fail on any breach.
- **P5.3 Golden benchmarks 1–3:** nightly against live APIs (stage 4), publishing cost, latency and autonomy trends.
- **P5.4 Packaging and signing:**
  - Tauri bundler: `.msi` (WiX) for Windows x64 and ARM64; a universal `.dmg` for macOS.
  - The sidecar daemon built per target.
  - Windows Authenticode; Apple Developer ID with notarization (hardened runtime for the sidecar too).
  - Installer ≤ 18 MB gate.
- **P5.5 Quality pass:**
  - axe plus a keyboard walk-through of every screen; a reduced-motion audit; a dark-theme review of all screens.
  - A phone-width reflow check (for the future companion); visual baselines locked; user docs.

---

## 6. Test and quality-gate mapping

| QA plan ID | What | Step |
|---|---|---|
| TC-DAG-01 … 04 | Diamond dependencies, mid-flight hire / dismissal, cyclic topology | P1.7 (TC-DAG-04 also P2.14) |
| TC-LOCK-01, 02 | Lease serialization, release on abort | P1.7 |
| TC-ROUTE-01, 02 | `$PREVIOUS_SENDER`, loop circuit breaker | P1.7 |
| TC-PEER-01 | Non-blocking consult | P1.7 |
| TC-BUDGET-01, 02 | 80 % / 100 %, top-up resume | P1.7, UI in P2.17 |
| TC-WIRE-01 … 03 | Replay, snapshot on large gap, 16 ms coalescing | P1.3, P2.2 |
| TC-UI-01 | Main-thread isolation while streaming | P2.2, P2.9 |
| TC-UI-02 | 12 walkers, 60 FPS, no collisions | P3.7, P3.10 |
| TC-UI-03 | Prompt edit and rollback byte-for-byte | P2.9, P2.14 |
| SEC-FS-01 … 04 | Traversal, symlink, protected files, fuel | P1.5 |
| SEC-CMD-01 … 04 | Injection, environment scrubbing, redaction, fork / memory bomb | P1.5, P4.3 |
| Stress A / B, CHAOS-01 … 03 | War room, soak, power loss, provider blackout, tap barrage | P5.1 (logic in P1.7) |
| Golden 1–3 | Live end-to-end benchmarks | P5.3 |
| CI stages 1–4 | Static, core and security, UI telemetry, nightly live | P0.2 → P1 → P2/P3 → P5 |
| SLA table | All quantitative budgets | Tracked from P0.3 (`budget-ledger.md`), enforced in P5.2 |

Added for the design: visual regression of each Appendix D checkpoint at 1440 × 900 (Playwright), axe on every screen, and a reduced-motion snapshot of the floor.

---

## 7. Risk register

| Risk | Impact | Mitigation |
|---|---|---|
| Installer over 18 MB (Wasmtime, vector store, embeddings, tree-sitter grammars) | Release gate fails | Measured in S3/S4: runtime-only Wasmtime +0.9 MB and sqlite-vec +0.07 MB compressed; the model is downloaded on first index; local embeddings live in an optional helper. Still unknown: `tool-ast`'s `.cwasm` with eight grammars |
| Client idle RAM over 50 MB with system webviews | Release gate fails | S1 defines the measurement; keep the webview lean (one window, no idle canvas rendering); agree a realistic target early |
| SharedWorker or loopback WebSocket blocked in WKWebView | Data layer redesign | S2 on day 1 of Phase 0; dedicated Worker fallback; a Tauri-event bridge as a last resort |
| Git model for parallel agents | Lost or corrupted work | ADR from S5; snapshot before every turn; property tests on undo; never touch your own checkout |
| tree-sitter does not build for `wasm32-wasip2` | `tool-ast` slips | Retired by S3: tree-sitter 0.27 and all eight grammars build with WASI SDK 34 (1.75 MB compressed `.cwasm`). What remains is the 619 MB SDK on every developer machine and CI runner (cache it in CI) |
| Docker egress allowlist complexity | Installs cannot be safely approved | S6; keep installs gated on Tier 3 until P4.3 lands |
| Live LLM non-determinism | Flaky gates | Every gate runs on `MockLlmServer`; live benchmarks run nightly only, with trend thresholds |
| Iso renderer cost with hundreds of `Graphics` objects | FPS under 60 | Bake static layers; pool dynamic objects; render on demand |
| Process-tree kills on Windows (antivirus, Job Object nesting) | Runaway builds | S7; test on clean Windows 11 VMs in CI |
| Prompt injection from repository content | An agent tries to exfiltrate | No network in the sandbox, secrets hidden, redaction, approvals for installs and deletes, security alerts |
| macOS notarization of the sidecar | Release blocked | Sign and notarize the sidecar in CI from the first macOS build |

---

## 8. Open questions for you

Each has a recommended default, so work can start without waiting.

1. **Floor view (D6):** isometric only, as designed (recommended), or also the top-down plan view?
2. **Office growth (D7):** 8 desks in the base room, as drawn (recommended), or 6 as the specs say?
3. **Closing the window (D19):** keep a tiny tray process for notifications (recommended), or exit the client completely?
4. **Embeddings:** answered 2026-11-30. A configured provider embeddings endpoint first; the local model as an option in a helper process (ADR-0024). Spike S4: a local model needs about 320 MB of RAM while indexing and about 6 minutes for a 50k-line repository on a 6-core laptop CPU.
5. **UI language:** English only, as designed, or also Persian (right-to-left)? Building RTL-safe from day one costs little; adding it later costs a lot.
6. **Release signing:** do you have an Apple Developer ID and a Windows code-signing certificate? Needed by Phase 5.
7. **Vector store:** answered 2026-11-30. `sqlite-vec` instead of LanceDB (D21, ADR-0024): +0.07 MB compressed, 5.4 ms p95 at 50k lines, no new storage engine.

---

## Appendix A — `tokens.css`

Generated from DS-Color, DS-Type and DS-Layout (Office Core DS v1.0). Values marked *derived* are not on DS-Color; they come from the Main-Night and TopBar artboards and need a design review.

```css
/* src/design/tokens.css */
:root {
  /* Type */
  --font-display: 'Space Grotesk', Inter, system-ui, sans-serif;
  --font-ui: Inter, system-ui, -apple-system, 'Segoe UI', Roboto, sans-serif;
  --font-mono: 'JetBrains Mono', ui-monospace, 'SF Mono', Menlo, Consolas, monospace;

  /* Spacing (4 px grid; 2/6/10 half-steps only for icon gaps) */
  --space-1: 4px; --space-2: 8px; --space-3: 12px; --space-4: 16px; --space-5: 20px;
  --space-6: 24px; --space-8: 32px; --space-10: 40px; --space-16: 64px;

  /* Radius */
  --radius-xs: 6px; --radius-sm: 8px; --radius-md: 10px; --radius-lg: 12px;
  --radius-xl: 14px; --radius-2xl: 16px; --radius-full: 999px;

  /* Controls */
  --control-sm: 32px; --control-md: 36px; --control-lg: 40px; --field-h: 38px;
  --topbar-h: 56px; --side-panel-w: 360px; --gauge-w: 212px;
  --drawer-w: 560px; --drawer-w-narrow: 460px;
  --dialog-confirm: 680px; --dialog-briefing: 720px; --dialog-editor: 1080px;

  /* Motion */
  --motion-instant: 80ms; --motion-fast: 140ms; --motion-base: 220ms; --motion-slow: 360ms;
  --ease-standard: cubic-bezier(0.2, 0, 0, 1);
  --ease-exit: cubic-bezier(0.4, 0, 1, 1);
  --walk-ms-per-tile: 280; /* read from JS */
  --stream-flush-hz: 30;   /* read from JS */

  /* Avatar tints: identity, not state; same in both themes */
  --tint-sky: #DDE7FB; --tint-lavender: #E6E0FA; --tint-pink: #FADFEA; --tint-teal: #D8EEF1;
  --tint-sage: #E3EAD6; --tint-sand: #F6E4CF; --tint-rose: #F6DADF; --tint-stone: #E9E4D8;
  --tint-navy: #26304D; /* Scrum Master only; white initials */
}

:root,
:root[data-theme="day"] {
  /* Neutrals */
  --canvas: #F4F3EF; --surface: #FFFFFF; --surface-subtle: #F8F7F4; --surface-muted: #EFEDE7;
  --divider: #F0EEE9; --border: #E8E5DE; --border-strong: #DAD6CC; --border-control: #8A867B;
  --ink: #17181C; --ink-secondary: #4A4C55; --ink-muted: #63656E;

  /* Action, decision, danger, strong */
  --action: #2F55D4; --action-hover: #2442AC; --action-ink: #2846C2; --action-strong: #1E3A99;
  --action-subtle: #E9EEFD; --action-track: #DCE4FB; --action-wash: #F7F9FF; --action-border: #C5D0F6;
  --decision: #7445D6; --decision-hover: #6236BE; --decision-ink: #6236BE;
  --decision-subtle: #F1EBFD; --decision-wash: #FBF9FF; --decision-border: #DCCEF7;
  --danger: #C42828; --danger-hover: #A31919; --danger-border: #F1C9C9; --danger-wash: #FFF7F7;
  --strong: #17181C; --strong-hover: #33353C; --strong-ink: #FFFFFF;
  --warning-border: #EEDCA6; --waiting-border: #F5CBAE;

  /* Status: ring / tint / ink-on-tint / glyph / desk screen */
  --idle: #2E9B55;    --idle-tint: #E4F4EA;    --idle-ink: #1C6B3A;    --idle-glyph: #FFFFFF;    --idle-screen: #3FBF6E;
  --working: #E3A008; --working-tint: #FFF4D6; --working-ink: #7F5600; --working-glyph: #3D2A00; --working-screen: #F2B533;
  --waiting: #EE6A1F; --waiting-tint: #FFE9DB; --waiting-ink: #A23F08; --waiting-glyph: #FFFFFF; --waiting-screen: #FF8A47;
  --error: #D63030;   --error-tint: #FDE4E4;   --error-ink: #A31919;   --error-glyph: #FFFFFF;   --error-screen: #F25555;
  --paused: #8B9099;  --paused-tint: #EEEFF1;  --paused-ink: #4F545C;  --paused-glyph: #FFFFFF;  --paused-screen: #44474E;

  /* Budget meters */
  --meter-run-fill: #2F55D4; --meter-run-track: #DCE4FB;
  --meter-soft-fill: #E3A008; --meter-soft-track: #FBEBC2;
  --meter-frozen-fill: #D63030; --meter-frozen-track: #F8D3D3;

  /* Board */
  --board-column: #EBE8E1;
  --col-backlog: #A8A397; --col-ready: #8A867B; --col-progress: #E3A008;
  --col-review: #5374DF; --col-blocked: #D63030; --col-done: #2E9B55;

  /* Data (status colours never stand in for a series) */
  --data-series: #2F55D4; --data-area: rgba(47, 85, 212, 0.10);
  --data-ramp-1: #A9BCF4; --data-ramp-2: #7D97EA; --data-ramp-3: #5374DF; --data-ramp-4: #2F55D4; --data-ramp-5: #1E3A99;

  /* Code (light code view in the inspector) */
  --code-keyword: #2846C2; --code-string: #2E7D4F; --code-line-no: #8A8C94;
  --code-added-bg: #EAF6EE; --code-added-no: #1C6B3A;
  /* Dark stream panels (both themes) */
  --stream-bg: #0F1115; --stream-border: #1F232B; --stream-ink: #EEEEF0;
  --stream-add: #7FDCA0; --stream-add-bg: rgba(63, 191, 110, 0.10);
  --stream-del: #FF8A8A; --stream-del-bg: rgba(242, 85, 85, 0.10);
  --stream-hunk: #8EA2FF; --stream-ctx: #B4B7BF; --stream-caret: #8EA2FF;

  /* Elevation and overlays */
  --e1: 0 1px 2px rgba(23, 24, 28, 0.05);
  --e2: 0 4px 12px rgba(23, 24, 28, 0.06), 0 1px 3px rgba(23, 24, 28, 0.05);
  --e3: 0 24px 64px rgba(23, 24, 28, 0.22), 0 4px 12px rgba(23, 24, 28, 0.08);
  --drawer-shadow: 0 12px 32px rgba(23, 24, 28, 0.14), 0 2px 6px rgba(23, 24, 28, 0.06);
  --scrim-dialog: rgba(23, 24, 28, 0.42);
  --scrim-drawer: rgba(23, 24, 28, 0.16);
  --focus-ring: 0 0 0 2px #FFFFFF, 0 0 0 4px #2F55D4;
  --field-focus-ring: 0 0 0 3px rgba(47, 85, 212, 0.20);

  /* Floor stage */
  --stage-bg: radial-gradient(120% 100% at 50% 30%, #FFFFFF 0%, #F5F1EA 60%, #ECE6DB 100%);
  --stage-border: #E6E1D7;
  --stage-shadow: 0 1px 2px rgba(23, 24, 28, 0.04), 0 18px 44px rgba(23, 24, 28, 0.07);
  --hud-bg: rgba(255, 255, 255, 0.86);
}

:root[data-theme="night"] {
  --canvas: #0F1115; --surface: #16181D; --surface-subtle: #1B1E24; --surface-muted: #23262E;
  --divider: #232833;       /* derived */
  --border: #2C3039;
  --border-strong: #343A47; /* derived */
  --border-control: #676D7B;
  --ink: #EEEEF0; --ink-secondary: #B4B7BF; --ink-muted: #8B8F99;

  --action: #4766EA; --action-ink: #8EA2FF; --action-track: #24305C;
  --action-subtle: #1C2233; /* derived */
  --decision: #7E57E0; --decision-ink: #B79CFF;
  --decision-subtle: #2A2142; /* derived, review */
  --danger-border: #4A2326; --danger-wash: #1C1416; /* derived */
  --strong: #EEEEF0; --strong-ink: #14171D; /* strong buttons invert at night */

  --idle: #3FBF6E;    --idle-tint: #15301F;    --idle-ink: #7FDCA0;
  --working: #F2B533; --working-tint: #352A0E; --working-ink: #F7CB62;
  --waiting: #FF8A47; --waiting-tint: #3A2213; --waiting-ink: #FFAA73;
  --error: #F25555;   --error-tint: #3B1717;   --error-ink: #FF8A8A;
  --paused: #8D929C;  --paused-tint: #24272D;  --paused-ink: #B4B8C0;

  --meter-run-fill: #8EA2FF; --meter-run-track: #24305C;
  --meter-soft-fill: #F2B533; --meter-soft-track: #3D3214;
  --meter-frozen-fill: #F25555; --meter-frozen-track: #3B1717;

  --data-ramp-1: #3E5BD6; --data-ramp-2: #5F7CF0; --data-ramp-3: #8EA2FF; --data-ramp-4: #BAC6FF;

  --stage-bg: radial-gradient(120% 100% at 50% 30%, #1C2335 0%, #11141C 62%, #0C0E13 100%);
  --stage-border: #1F2430;
  --stage-shadow: 0 24px 60px rgba(0, 0, 0, 0.45);
  --hud-bg: rgba(20, 23, 29, 0.78);
}

/* Type scale (DS-Type) */
.t-display  { font: 600 48px/54px var(--font-display); letter-spacing: -0.02em; }
.t-title-xl { font: 600 30px/36px var(--font-display); letter-spacing: -0.02em; }
.t-title-lg { font: 600 24px/30px var(--font-display); letter-spacing: -0.01em; }
.t-title-md { font: 600 20px/26px var(--font-display); }
.t-title-sm { font: 600 16px/22px var(--font-display); }
.t-body-lg  { font: 400 15px/23px var(--font-ui); }
.t-body     { font: 400 14px/20px var(--font-ui); }
.t-body-sm  { font: 500 13px/19px var(--font-ui); }
.t-caption  { font: 400 12px/16px var(--font-ui); color: var(--ink-secondary); }
.t-overline { font: 600 11px/16px var(--font-ui); letter-spacing: 0.06em; text-transform: uppercase; color: var(--ink-muted); }
.t-mono-md  { font: 500 13px/20px var(--font-mono); }
.t-mono-sm  { font: 400 11.5px/16px var(--font-mono); color: var(--ink-secondary); }

@media (prefers-reduced-motion: reduce) {
  :root { --motion-fast: 0ms; --motion-base: 0ms; --motion-slow: 0ms; }
}
```

## Appendix B — Glyphs, icons and role keys

**Status glyphs** (12 × 12 viewBox, drawn on a filled circle in the ring colour, stroke 1.5–1.7, round caps):

| State | Path | Glyph colour |
|---|---|---|
| Idle | `M3.2 6.3 5.2 8.3 8.8 4.4` | `#FFFFFF` |
| Working | `M3.4 6h.01M6 6h.01M8.6 6h.01` | `#3D2A00` |
| Waiting | `M6 3.4V6.2L7.9 7.4` | `#FFFFFF` |
| Error | `M6 3.3V6.6M6 8.7h.01` | `#FFFFFF` |
| Paused | `M4.6 3.8V8.2M7.4 3.8V8.2` | `#FFFFFF` |

**Interface icons:** 24 px grid, 1.75 stroke (2.0 at 16 px), round caps and joins, outline only (play, the gate diamond and the status glyphs are filled). Sizes are 16 inline, 20 in rows, 24 in toolbars.

`clock` `budget` `alerts` `ask` `hire` `team` `settings` `pause` `play` `tap` `inspect` `edit` `dismiss` `undo` `history` `handoff` `board` `workflow` `library` `document` `folder` `branch` `terminal` `model` `lock` `key` `shield` `pin` `search` `attach` `upload` `download` `archive` `bottleneck` `warning` `info` `zoom-in` `fit` `close` `next`

**Role glyphs and tints:**

| Role | Key | Tint |
|---|---|---|
| Product Analyst | `PM_ANALYST` | Sky `#DDE7FB` |
| System Architect | `ARCHITECT` | Lavender `#E6E0FA` |
| UI/UX Designer | `UI_DESIGNER` | Pink `#FADFEA` |
| Frontend Developer | `FRONTEND_DEV` | Teal `#D8EEF1` |
| Backend Developer | `BACKEND_DEV` | Sage `#E3EAD6` |
| QA Tester | `QA_TESTER` | Sand `#F6E4CF` |
| Scrum Master | `SCRUM_MASTER` | Navy `#26304D` (white glyph) |
| Security Auditor | `SECURITY_AUDITOR` | Rose `#F6DADF` |
| DevOps Engineer | `DEVOPS` | Sage `#E3EAD6` |
| Technical Writer | `TECH_WRITER` | Stone `#E9E4D8` |
| Performance Optimizer | `PERF_OPTIMIZER` | Sky `#DDE7FB` |
| Custom role | `CUSTOM` | Muted `#EFEDE7` (puzzle piece) |

The full path data lives in `design/DS-Icons.dc.html`. `xtask extract-icons` turns it into `src/design/icons.ts`, so nothing is retyped by hand.

## Appendix C — Day-1 commands (Windows)

The repository is already scaffolded (Phase 0). Run these in PowerShell from the repo folder.

```powershell
# Recommended once: the MSVC C++ workload, then MSVC as the default Rust host (ADR-0022).
# If Visual Studio is already installed, add "Desktop development with C++" in the Visual Studio Installer instead.
winget install --id Microsoft.VisualStudio.2022.BuildTools --override "--wait --passive --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
rustup set default-host x86_64-pc-windows-msvc

# Toolchain and dependencies: rustup reads rust-toolchain.toml (1.97.1 + wasm32-wasip2)
rustup toolchain install
pnpm install

# Until MSVC is installed (windows-gnu only): keep build output out of the repo path, which has spaces
$env:CARGO_TARGET_DIR = "C:\dev\vao-target"

# Everyday commands
cargo build --workspace
cargo xtask build-wasm        # WASI tool components (wasm32-wasip2)
cargo xtask extract-icons     # regenerate src/design/icons.ts from design/DS-Icons.dc.html
pnpm dev                      # web client at http://localhost:1420
pnpm tauri dev                # desktop window
pnpm typecheck
pnpm test
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

`tool-ast` also needs the WASI SDK for tree-sitter's C sources (spike S3):

```powershell
# WASI SDK 34 (619 MB; 1.5 GB unpacked). Check the SHA-256 against the digest GitHub lists for
# the release asset: cccb5c323a9b34f0349a9b09e8804a0a7632c68c3310f4b5f437ed57d7e71d8f.
# Behind a proxy that blocks certificate-revocation checks, add --ssl-revoke-best-effort.
curl.exe -L -C - -o wasi-sdk-34.0-x86_64-windows.tar.gz https://github.com/WebAssembly/wasi-sdk/releases/download/wasi-sdk-34/wasi-sdk-34.0-x86_64-windows.tar.gz
(Get-FileHash wasi-sdk-34.0-x86_64-windows.tar.gz -Algorithm SHA256).Hash
tar -xzf wasi-sdk-34.0-x86_64-windows.tar.gz -C C:\dev   # any folder without spaces
$env:WASI_SDK_PATH = "C:\dev\wasi-sdk-34.0-x86_64-windows"   # the cc crate needs nothing else
```

## Appendix D — Golden scenario checkpoints

These are the states the design draws. The golden scenario (P0.6) must reproduce each one; visual baselines use them.

| Checkpoint | Time | Floor scene | Top bar | What must be true |
|---|---|---|---|---|
| `kickoff` | before start | `kickoff` | `draft`, alerts 0, "Draft · not started" | 7 agents idle at their desks; open desks dashed; board empty |
| `gate` | 14:00–14:02 | live | `gate` ($0.61, "On hold"), alerts 1 | Blueprint gate pending; 4 deliverables; pre-check has one "needs your call" |
| `live` | 14:10–14:11 | `live` | `live` ($1.42 / $5.00, $4.56/h), alerts 3 | 6 of 17 done. Kai and Omar working; Ravi error on TSK-108 (rework 3/3, beacon); Mia walking a bug report to Ravi; Sara waiting; Nora and Lena idle; Theo benched; Sam at the board; Kai consulting Omar |
| `tap` | 14:11–14:12 | `tap` | `live` | Kai paused for your directive (Waiting); the rest keep working |
| `warning` | ~14:25 | live | `warning` ($4.12, "Soft cap 80%") | Sam's 80 % warning in Activity and Alerts |
| `frozen` | 14:31 | `frozen` | `frozen` ($5.00, "Paused"), running off | Everyone paused; 13 of 17 done; budget-cap dialog open; 4 tasks on hold |
| `done` | 14:34 | `done` | `done` ($2.85, "Complete"), running off, "Delivered · 42 min" | 17 of 17 done; delivery report KPIs: 31 min, 15 of 17 autonomous, $0.71 per story |

Each checkpoint is captured in day mode at 1440 × 900. `live` is also captured at night (Main-Night).
