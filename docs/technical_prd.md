# Technical Product Requirements Document (Technical PRD) & System Architecture Specification
**Product Name:** Virtual AI Software Office (`office-core`)  
**Architecture Paradigm:** Local-First Decoupled Daemon + Capability-Based Wasmtime Sandbox + Thin GPU-Accelerated Client  
**Target Platforms:** macOS (Apple Silicon & Intel), Windows 10/11 (x64/ARM64), with Remote Companion Readiness (iOS/Android)  
**Document Version:** 1.0 (Enterprise Architecture Baseline)  

---

## 1. Executive Technical Vision & Architectural Goals

### 1.1 Architectural Mandate
The Virtual AI Software Office is a local-first, single-machine enterprise multi-agent orchestration platform designed to simulate and execute a real-world software engineering organization. Unlike browser-heavy or Python-dependent agent wrappers, the system is engineered around strict process isolation, deterministic state management, zero garbage-collection pauses in the core runtime, and hardware-accelerated 2D spatial rendering.

### 1.2 Core Non-Functional Requirements (NFRs)
1. **Zero-Dependency One-Click Launch:** Delivered as a self-contained native binary package. Users must not be required to pre-install Python, Node.js, or external database daemons to launch the office or run core orchestration.
2. **Ultra-Low Resource Footprint:**
   * **Background Daemon Idle RAM:** `< 25 MB`
   * **Thin Desktop Client Idle RAM:** `< 55 MB`
   * **Combined Peak RAM under 8 Concurrent Streaming Agents:** `< 220 MB` (excluding isolated child build processes).
3. **Crash & UI-Freeze Immunity:** High-frequency token streaming, AST parsing, and subprocess execution must never block the UI main thread or degrade the 60 FPS 2D office simulation.
4. **Background Persistence:** Closing the desktop GUI window terminates only the thin client; the core daemon continues executing active DAG pipelines, running tests, and persisting state until tasks complete or require human-in-the-loop (HITL) approval.
5. **Mobile & Remote Extensibility:** All state mutations and telemetry streams flow over a versioned local IPC/WebSocket wire protocol, enabling future mobile companion apps to connect seamlessly over encrypted local tunnels (e.g., Tailscale/WireGuard/LAN TLS).

---

## 2. High-Level System Topology

The system is strictly partitioned into **four decoupled execution layers**:

```
+-----------------------------------------------------------------------------------+
|                        LAYER 4: THIN DESKTOP / MOBILE CLIENT                      |
|  +-----------------------+   +-----------------------+   +---------------------+  |
|  |   SolidJS UI Panels   |   |    PixiJS v8 Canvas   |   |  CodeMirror 6 View  |  |
|  | (Kanban, HR, Inspect) |   | (60fps GPU Top-Down)  |   | (Live Diff/Stream)  |  |
|  +-----------+-----------+   +-----------+-----------+   +----------+----------+  |
|              |                           |                          |             |
|              +---------------------------+--------------------------+             |
|                                          |                                        |
|                          +---------------v---------------+                        |
|                          |         SharedWorker          |                        |
|                          | (State Store, Ring Buffers,   |                        |
|                          |  Delta Decode, WS Multiplex)  |                        |
|                          +---------------+---------------+                        |
+------------------------------------------|----------------------------------------+
                                           | Local IPC (Unix Socket / Named Pipe)
                                           | or Authenticated Local WebSocket (Binary/JSON)
+------------------------------------------v----------------------------------------+
|                     LAYER 1: RUST CORE DAEMON (`office-daemon`)                   |
|  +-----------------------+   +-----------------------+   +---------------------+  |
|  |  DAG Workflow Engine  |   |  Scrum Master Engine  |   |   Model Router &    |  |
|  | (Tokio State Machine) |   | (Deterministic + LLM) |   |  Budget Guardrails  |  |
|  +-----------+-----------+   +-----------+-----------+   +----------+----------+  |
|              |                           |                          |             |
|  +-----------v---------------------------v--------------------------v----------+  |
|  |                        Event Bus (tokio::sync::broadcast)                   |  |
|  +-----------+---------------------------+--------------------------+----------+  |
|              |                           |                          |             |
|  +-----------v-----------+   +-----------v-----------+   +----------v----------+  |
|  |   SQLite (WAL Mode)   |   |  LanceDB Vector Store |   |  MCP Client Bridge  |  |
|  | (Tasks, Ledger, Logs) |   | (Code & Office Wiki)  |   |  (External Tools)   |  |
|  +-----------------------+   +-----------------------+   +----------+----------+  |
+---------------------------------------------------------------------|-------------+
                                                                      |
+---------------------------------------------------------------------v-------------+
|                   LAYER 2 & 3: SANDBOXED EXECUTION & WORKSPACE                    |
|  +-----------------------------------+   +-------------------------------------+  |
|  |    Wasmtime (WASI) Micro-Sandbox  |   |   OS-Restricted / Docker Subprocess |  |
|  |  (File Ops, AST Parse, Linters)   |   |  (npm/cargo/pytest Build & Test)    |  |
|  +-----------------------------------+   +-------------------------------------+  |
+-----------------------------------------------------------------------------------+
```

---

## 3. Repository & Monorepo Architecture

The codebase is organized as a clean workspace separating Rust core crates, Wasmtime guest plugins, and the TypeScript/SolidJS frontend:

```text
virtual-ai-office/
├── Cargo.toml                     # Rust workspace root
├── crates/
│   ├── office-protocol/           # Shared wire types, event schemas, serialization
│   ├── office-daemon/             # Standalone background daemon binary
│   ├── office-engine/             # DAG scheduler, state machine, HITL interrupt logic
│   ├── office-scrum/              # Telemetry analyzer, bottleneck rules, standup generator
│   ├── office-llm/                # Multi-provider HTTP/2 streaming client & token accounting
│   ├── office-sandbox/            # Wasmtime host runtime & OS process jail manager
│   ├── office-mcp/                # Model Context Protocol (MCP) stdio/SSE client
│   └── office-db/                 # SQLite WAL repository + LanceDB vector embeddings
├── wasm-tools/                    # Sandboxed WASI tool modules compiled to .wasm
│   ├── tool-fs/                   # Path-jailed filesystem read/write/patch
│   ├── tool-ast/                  # Tree-sitter structural code search & symbol extraction
│   └── tool-git/                  # Branch management, atomic commits, diff generation
├── apps/
│   └── desktop-client/            # Tauri v2 shell + SolidJS + PixiJS v8 frontend
│       ├── src-tauri/             # Tauri native bridge (daemon lifecycle, tray icon)
│       └── src/
│           ├── workers/           # SharedWorker (WS client, state normalization, log ring)
│           ├── office-canvas/     # PixiJS v8 engine (tilemap, pathfinding, agent sprites)
│           ├── stores/            # Fine-grained SolidJS signals synced from SharedWorker
│           └── components/        # Kanban board, Agent Inspector, HR Modal, Cost HUD
└── docs/
    ├── business_prd.md
    └── technical_prd.md
```

---

## 4. Layer 1: Rust Core Daemon (`office-daemon`)

### 4.1 Daemon Lifecycle & Process Management
* **Single-Instance Lock:** Uses an OS-level file lock (`flock` on macOS/Linux, `LockFileEx` on Windows) in `~/.virtual-office/daemon.lock` to guarantee only one daemon instance manages a workspace at any time.
* **Auto-Spawn & Attach:** When the Tauri desktop app launches, it checks for an active daemon socket (`~/.virtual-office/run/office.sock` on macOS/Linux or `\\.\pipe\virtual-office-daemon` on Windows). If absent, Tauri spawns `office-daemon` as a detached background process (`CREATE_NO_WINDOW` / `setsid`) and attaches once the health endpoint responds.
* **Graceful Shutdown & Checkpointing:** On `SIGTERM`/`SIGINT` or explicit user shutdown, the daemon pauses active LLM streams at token boundaries, flushes pending SQLite WAL checkpoints, and saves exact DAG execution snapshots so work resumes seamlessly on restart.

### 4.2 Custom DAG Workflow & State Machine Engine (`office-engine`)
Instead of heavyweight Python orchestration frameworks, the core executes a deterministic, event-driven Directed Acyclic Graph (DAG) engine built on `tokio`:

* **Task Node States:**
  * `BACKLOG`: Defined in project plan, waiting for dependency resolution.
  * `READY`: All upstream dependencies (`depends_on`) have reached `DONE`; eligible for scheduling.
  * `ASSIGNED`: Claimed by an idle agent matching the required role capability.
  * `EXECUTING`: Agent is actively streaming LLM reasoning or invoking sandboxed tools.
  * `PAUSED_HITL`: Interrupted via user **Tap-on-Shoulder** or awaiting explicit human approval gate.
  * `IN_REVIEW`: Submitted to QA/Tester or Code Reviewer agent for verification.
  * `REJECTED_REWORK`: Failed automated tests or review; routed back to author agent with structured error diagnostics (increments `rework_count`).
  * `DONE`: Verified, committed to task branch, and downstream nodes unlocked.

* **Parallel Execution & Lock Management:**
  * Independent `READY` nodes (e.g., `Frontend Login UI` and `Backend Auth API`) are dispatched concurrently across available specialist agents.
  * **File-Level Advisory Locking:** Before an agent writes to a file path, `office-engine` acquires a lightweight read/write lease in memory. If two parallel agents attempt to modify the same file simultaneously, the second agent yields asynchronously until the lease releases, preventing merge corruption.

* **Tap-on-Shoulder Interrupt Mechanics:**
  1. User clicks an active agent in the UI and sends a live directive (e.g., *"Use Zustand instead of Redux"*).
  2. Client sends `Command::InterruptAgent { agent_id, directive }`.
  3. `office-engine` triggers a `tokio_util::sync::CancellationToken` on the current HTTP/2 LLM stream.
  4. Partial tool calls are rolled back if uncommitted; the user's directive is injected as a high-priority `System/User Override` message into the agent's context window.
  5. Agent transitions `PAUSED_HITL -> EXECUTING` and resumes immediately with updated constraints.

### 4.3 Multi-Provider Model Router & Budget Circuit Breakers (`office-llm`)
* **Unified Streaming Client:** Built on `reqwest` with HTTP/2 multiplexing and Server-Sent Events (SSE) zero-copy line parsing.
* **Provider Adapters:**
  * **OpenRouter / OpenAI-Compatible API:** Access to Claude, GPT, DeepSeek, Gemini, and Qwen models via a single API key.
  * **Anthropic Native Messages API:** Direct support for prompt caching (`cache_control`) to cut repeated codebase/wiki context costs by up to 80%.
  * **Local Ollama / llama.cpp Endpoint:** Zero-cost local inference (`http://localhost:11434`) for privacy-sensitive tasks or offline work.
* **Per-Role Model Routing:** Each agent profile binds to a primary model and a fallback model (e.g., *Architect -> Claude Sonnet*, *Frontend/Backend Coder -> DeepSeek V4*, *QA Tester -> Gemini Flash-Lite*).
* **Cost Governance & Circuit Breakers:**
  * Real-time token counter tracks `prompt_tokens`, `cached_tokens`, and `completion_tokens` per call, calculating exact USD cost from an updatable local pricing table.
  * **Soft Cap Alert:** At 80% of project budget, Scrum Master emits a warning event.
  * **Hard Cap Freeze:** At 100% of project budget, all `EXECUTING` tasks pause cleanly at the next step boundary until the user raises the budget ceiling.
  * **Infinite Loop Guardrail:** If a task exceeds `max_rework_cycles` (default: `3`) between Coder and Tester, the engine halts the loop and flags the task as `BLOCKED` for user intervention.

### 4.4 Scrum Master Intelligence Engine (`office-scrum`)
The Scrum Master operates as a hybrid **Deterministic Telemetry Analyzer + Periodic LLM Advisor**:

1. **Deterministic Rules Engine (Runs every 2 seconds, 0 token cost):**
   * **Idle-Starvation Detection:** Detects when Role A (e.g., Frontend) is `IDLE` for `> 30s` while `READY` frontend tasks exist or while upstream API contracts are delayed.
   * **Bottleneck & Queue Depth Analysis:** Flags when any role's queue exceeds `3x` the active agent count for that role and recommends hiring a specialist clone.
   * **Failure Loop Detection:** Alerts immediately when any task hits `rework_count >= 2`.
2. **On-Demand & Milestone LLM Synthesis:**
   * Triggered when the user clicks the Scrum Master avatar ("Daily Standup") or upon phase completion. Synthesizes recent event logs, token burn rate, completed artifacts, and active blockers into a concise executive briefing.

---

## 5. Layer 2 & 3: Sandboxing, Tools & MCP Bridge

### 5.1 Capability-Based Wasmtime Micro-Sandbox (`office-sandbox`)
Core file manipulation, AST parsing, and structured diffing execute inside **Wasmtime** using the WebAssembly System Interface (**WASI Preview 2**):
* **Directory Pre-opening (`preopened_dir`):** Each WASI guest instance is granted access *exclusively* to the active project workspace directory. Path traversal attempts (`../../etc/passwd` or `C:\Windows`) are rejected at the Wasmtime capability boundary before touching the host OS kernel.
* **Fuel & Memory Metering:** Each tool invocation is allocated a strict Wasmtime `fuel` budget (CPU instruction limit) and linear memory cap (`64 MB`), preventing runaway regexes or malformed AST parses from consuming host resources.

### 5.2 Build & Test Execution Sandbox
When the **QA / Tester** or **Backend** agent needs to execute project toolchains (`cargo test`, `npm run build`, `pytest`):
* **Tier 1 (Preferred — Docker Container Isolation):** If a local Docker/Podman socket is available, commands run inside an ephemeral container mounting the workspace volume with `--network=none` (unless package installation is explicitly permitted) and `--memory=1g --cpus=2`.
* **Tier 2 (Fallback — OS-Restricted Subprocess):** If Docker is absent, commands run as constrained child processes (`std::process::Command`) with:
  * Working directory locked to workspace root.
  * Sanitized environment variables (stripping user API keys, SSH keys, and cloud credentials from `env`).
  * Hard wall-clock timeout (default: `120s`) killing the entire process group on expiry.

### 5.3 Model Context Protocol (`office-mcp`)
* Implements an **MCP Client** supporting both `stdio` child-process servers and `HTTP/SSE` servers.
* Enables dynamic attachment of external tools (e.g., Playwright/Browser MCP for visual UI verification, PostgreSQL MCP for schema inspection, GitHub MCP) to specific agent roles without modifying core daemon Rust code.

---

## 6. Persistence & Semantic Memory Layer (`office-db`)

### 6.1 SQLite Relational Store (WAL Mode)
Configured with `PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; PRAGMA busy_timeout = 5000;` to allow concurrent non-blocking reads from the UI alongside high-frequency writes from multiple agents.

#### Core Schema Definition:
```sql
-- Active Software Projects
CREATE TABLE projects (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    workspace_path TEXT NOT NULL UNIQUE,
    status TEXT NOT NULL CHECK(status IN ('ACTIVE', 'PAUSED', 'COMPLETED', 'ARCHIVED')),
    budget_limit_usd REAL NOT NULL DEFAULT 10.0,
    spent_usd REAL NOT NULL DEFAULT 0.0,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

-- Hired AI Agents (Virtual Office Staff)
CREATE TABLE agents (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    role TEXT NOT NULL, -- 'ANALYST', 'ARCHITECT', 'FRONTEND', 'BACKEND', 'QA', 'SCRUM_MASTER', 'CUSTOM'
    system_prompt TEXT NOT NULL,
    primary_model TEXT NOT NULL,
    fallback_model TEXT,
    desk_x INTEGER NOT NULL,
    desk_y INTEGER NOT NULL,
    avatar_sprite TEXT NOT NULL,
    state TEXT NOT NULL CHECK(state IN ('IDLE', 'MOVING', 'THINKING', 'CODING', 'TESTING', 'BLOCKED', 'FROZEN')),
    current_task_id TEXT,
    allowed_tools_json TEXT NOT NULL, -- JSON array of permitted MCP/WASI tools
    created_at INTEGER NOT NULL
);

-- DAG Task Nodes
CREATE TABLE tasks (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    parent_task_id TEXT REFERENCES tasks(id),
    title TEXT NOT NULL,
    description TEXT NOT NULL,
    assigned_role TEXT NOT NULL,
    assigned_agent_id TEXT REFERENCES agents(id) ON DELETE SET NULL,
    status TEXT NOT NULL CHECK(status IN ('BACKLOG', 'READY', 'ASSIGNED', 'EXECUTING', 'PAUSED_HITL', 'IN_REVIEW', 'REJECTED_REWORK', 'DONE')),
    priority INTEGER NOT NULL DEFAULT 2,
    rework_count INTEGER NOT NULL DEFAULT 0,
    git_branch TEXT,
    acceptance_criteria_json TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

-- DAG Dependency Edges
CREATE TABLE task_dependencies (
    task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
    depends_on_task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
    PRIMARY KEY (task_id, depends_on_task_id)
);

-- Inter-Agent Handoff Artifacts & Audit Trail
CREATE TABLE handoffs (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
    from_agent_id TEXT REFERENCES agents(id),
    to_agent_id TEXT REFERENCES agents(id),
    handoff_type TEXT NOT NULL CHECK(handoff_type IN ('SPEC_DELIVERY', 'CODE_SUBMIT', 'QA_PASS', 'QA_REJECT', 'HITL_OVERRIDE')),
    summary TEXT NOT NULL,
    artifact_paths_json TEXT NOT NULL,
    created_at INTEGER NOT NULL
);

-- Granular Token & Cost Accounting Ledger
CREATE TABLE token_ledger (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    agent_id TEXT NOT NULL REFERENCES agents(id),
    task_id TEXT REFERENCES tasks(id),
    model_id TEXT NOT NULL,
    prompt_tokens INTEGER NOT NULL,
    cached_tokens INTEGER NOT NULL DEFAULT 0,
    completion_tokens INTEGER NOT NULL,
    cost_usd REAL NOT NULL,
    timestamp INTEGER NOT NULL
);
```

### 6.2 Embedded Vector Memory (`LanceDB`)
* **Purpose:** Prevents blowing up token budgets by sending entire repositories on every LLM turn.
* **Incremental AST Indexing:** Watches workspace file modifications via the `notify` crate, chunks code structurally using `tree-sitter` (by function, class, or module), generates embeddings locally (using a lightweight quantized ONNX model like `bge-small-en-v1.5` or API embeddings), and stores vectors in `.virtual-office/lancedb/`.
* **Shared Office Wiki:** Architecture specs (`ARCHITECTURE.md`), API contracts (`openapi.yaml`), and PRD requirements are pinned with high retrieval priority so Frontend and Backend agents stay aligned on interfaces.

---

## 7. Wire Protocol & Real-Time Event Streaming (`office-protocol`)

All communication between `office-daemon` and clients uses strongly-typed messages serialized via **MessagePack** (binary mode for high-frequency token/movement streams) or **JSON** (debug mode):

### 7.1 Daemon -> Client Events (`ServerEvent`)
* `OfficeSnapshot { project, agents, tasks, dependencies, budget }`: Sent on initial client connection or reconnection.
* `AgentStateChanged { agent_id, prev_state, new_state, task_id, status_bubble }`: Drives sprite animations and status badges.
* `AgentWalkTriggered { agent_id, from_desk, to_desk, path_nodes, handoff_id }`: Instructs the 2D canvas to animate an avatar walking to deliver an artifact.
* `TokenStreamChunk { agent_id, task_id, stream_type, delta_text }`: Streams live LLM reasoning (`THOUGHT`) or file edits (`CODE`) into the SharedWorker ring buffer.
* `TaskTransitioned { task_id, from_status, to_status, assigned_agent_id, rework_count }`: Updates Kanban board columns instantaneously.
* `ScrumAlert { severity, alert_type, message, suggested_action }`: Displays Scrum Master notifications (e.g., bottleneck warning, budget threshold).
* `BudgetUpdated { spent_usd, limit_usd, agent_breakdown }`: Updates live cost HUD.

### 7.2 Client -> Daemon Commands (`ClientCommand`)
* `SubmitProjectPrompt { prompt, budget_limit_usd }`: Initiates Analyst decomposition into a task DAG.
* `HireAgent { name, role, primary_model, fallback_model, desk_coords, allowed_tools }`: Spawns a new agent entity and workstation.
* `FireOrFreezeAgent { agent_id, action }`: Pauses (`FROZEN`) or removes an idle agent.
* `AssignTaskManually { task_id, agent_id }`: Drag-and-drop assignment from Kanban or direct click onto an `IDLE` agent desk.
* `InterruptAgent { agent_id, directive }`: Triggers Tap-on-Shoulder pause and prompt injection.
* `ApproveGate { task_id, approved, feedback }`: Resolves `PAUSED_HITL` review gates.

---

## 8. Layer 4: Thin Client & GPU 2D Office Pipeline (`desktop-client`)

### 8.1 Off-Main-Thread Architecture (`SharedWorker`)
To ensure high-velocity token streams from 8+ concurrent agents never trigger UI frame drops:
1. The **SharedWorker** owns the persistent WebSocket/IPC connection to `office-daemon`.
2. Incoming `TokenStreamChunk` events are appended into pre-allocated **Ring Buffers** (`max 5,000 lines per agent`) inside the worker, avoiding main-thread garbage collection churn.
3. UI components subscribe only to the currently inspected agent's buffer at a throttled `30 Hz` flush cadence, while critical state transitions (`AgentStateChanged`, `TaskTransitioned`) dispatch immediately via lightweight message channels to **SolidJS Signals**.

### 8.2 SolidJS Fine-Grained UI Panels
* **Zero Virtual DOM Overhead:** SolidJS compiles templates to direct DOM mutations, updating individual Kanban cards, cost counters, and status badges without diffing component trees.
* **Key HUD & Panels:**
  * **Top Command Bar:** Project selector, Global Play/Pause toggle, Live Burn-Rate & Budget Gauge (`$1.42 / $10.00`), and "+ Hire Agent" button.
  * **Scrum Master Drawer / Kanban Overlay:** Live 4-column board (`Backlog`, `In Progress`, `Review/QA`, `Done`), dependency graph visualizer, and Scrum Master bottleneck advisories.
  * **Agent Desk Inspector (Slide-over Drawer):** Opens when clicking any agent workstation; features live **CodeMirror 6** streaming diff view, reasoning trace tab, and the **Tap-on-Shoulder** direct chat input.

### 8.3 PixiJS v8 Top-Down 2D Office Engine
* **GPU Rendering Pipeline:** Uses **PixiJS v8** with WebGPU backend (automatic fallback to WebGL2) inside an isolated canvas container running a fixed `60 FPS` ticker.
* **Spatial Grid & A* Pathfinding:**
  * The office floor is represented as a lightweight 2D tile grid (`32x32` logical cells).
  * When an `AgentWalkTriggered` event arrives (e.g., Analyst finishes PRD and hands off to Architect), a deterministic **A* pathfinder** computes the walk route around desks and walls, animates the avatar sprite carrying a document icon to the target desk, triggers a brief handoff particle effect, and returns the avatar to its home workstation.
* **Dynamic Desk Spawning:** Hiring a new agent dynamically places an unoccupied workstation sprite onto the floor grid (expanding office room wings automatically when team size exceeds 6, 12, or 18 agents).
* **Viewport Controls:** Smooth GPU zoom (overview of entire floor vs. close-up on a specific team pod), click-to-select workstations, and visual status halos (`Green = Idle`, `Amber Pulse = Working`, `Red Beacon = Blocked/Needs Input`).

---

## 9. Security, Privacy & Reliability Engineering

1. **Local-First Data Sovereignty:** All source code, SQLite databases, LanceDB embeddings, and execution logs remain 100% on the user's local filesystem (`~/.virtual-office/`). No telemetry or project code is ever transmitted to third-party servers other than the user-configured LLM API endpoints.
2. **OS Keychain Secret Storage:** API keys (OpenRouter, Anthropic, OpenAI) are stored encrypted in **macOS Keychain** or **Windows Credential Manager** via the `keyring` crate—never written in plaintext to SQLite or `.env` files.
3. **Git Safety Branching:** Agents never commit directly to `main` or `master`. `office-daemon` creates an isolated `ai-office/<project-slug>` integration branch and per-task feature branches (`ai-office/task-<id>`), allowing one-click rollback or clean PR review by the user.
4. **Resilient Reconnection:** If the LLM provider returns `429 Rate Limit` or `503 Overloaded`, `office-llm` applies exponential backoff with jitter and automatically fails over to the agent's configured `fallback_model` without dropping the task state.

---

## 10. Phased Engineering Delivery Plan

| Phase | Deliverable Scope | Exit Criteria / Verification |
| :--- | :--- | :--- |
| **Phase 1: Core Daemon & DAG Engine** | `office-protocol`, `office-db` (SQLite WAL), `office-llm` (streaming + cost tracking), `office-engine` (DAG + Tap-on-Shoulder), `office-sandbox` (Wasmtime file/AST tools). | CLI test harness executes a 3-agent pipeline (Analyst -> Coder -> QA) building and testing a sample app with `< 25 MB` daemon RAM. |
| **Phase 2: Thin Client & Scrum HUD** | Tauri v2 shell, `SharedWorker` state sync, SolidJS HUD, Live Kanban Board, Agent Inspector with CodeMirror 6, and HR Hiring Modal. | User can launch desktop app with one click, hire/freeze agents, inspect live streaming code, and interrupt agents mid-task. |
| **Phase 3: 2D Top-Down Office Canvas** | PixiJS v8 tilemap renderer, animated agent sprites, status halos, A* pathfinding handoff animations, and dynamic desk expansion. | Locked `60 FPS` canvas rendering under 8 concurrent streaming agents with total combined RAM `< 150 MB`. |
| **Phase 4: Scrum Intelligence & MCP** | `office-scrum` bottleneck rules, LanceDB incremental AST RAG indexing, Docker test sandbox tier, and external MCP server bridge. | Scrum Master detects bottlenecks automatically; agents query large codebases via LanceDB without exceeding token budgets. |
