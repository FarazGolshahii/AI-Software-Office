# Dynamic Agent Configuration, Prompt Architecture & Collaboration Topology Specification (`agent_prompts_and_sop.md`)

**Document Purpose:** Defines the fully editable, user-driven agent configuration architecture, dynamic role creation schema, inter-agent collaboration & handoff topology, and runtime prompt compilation pipeline for the Virtual AI Software Office (`office-core`).  
**Design Philosophy:** Zero hardcoded role lock-in. Every employee in the virtual office is a first-class, user-configurable entity whose persona, system prompt, tool permissions, and collaboration graph (who they receive work from, who they collaborate with, and who they hand off to) are dynamically defined and editable at runtime via the UI or project templates.

---

## 1. Core Architectural Principle: User-Owned Prompts & Dynamic Collaboration Graph

Unlike rigid multi-agent frameworks with hardcoded prompts and fixed pipelines, `office-core` separates **System Execution Mechanics** (which the daemon enforces automatically) from **Role Identity, Instructions & Collaboration Routing** (which the user authors, edits, and rewires freely):

1. **Full Runtime Prompt Editability:**
   * Every agent has an editable `system_prompt` stored in SQLite (`agents.system_prompt`) and exposed in the UI (**Agent Inspector -> Prompt & Config Tab**).
   * Users can edit an agent's prompt before starting a project, between tasks, or mid-execution (via **Tap-on-Shoulder** with an option to *"Save directive permanently to agent's System Prompt"*).
   * No role prompts are hardcoded into the Rust binary; starter presets are simply importable JSON/Markdown templates that users can freely modify, duplicate, or delete.
2. **Explicit Collaboration & Routing Topology per Agent:**
   * When hiring or editing any employee, the user explicitly configures their **Collaboration Graph**:
     * **Receives Work From (`upstream_roles`):** Which roles or triggers can assign/route tasks into this agent's inbox.
     * **Collaborates / Consults With (`peer_roles`):** Which agents this employee can ping for clarification, shared context, or parallel co-working without formally ending their task.
     * **Hands Off To (`downstream_routes`):** Conditional routing rules defining where completed artifacts go next (e.g., *On Success -> route to `QA_TESTER` or `HUMAN_APPROVAL`; On Rejection -> route back to `upstream_sender`*).
3. **System-Injected Structural Envelope:**
   * Because users write free-form prompts, the daemon wraps every user-authored prompt inside a lightweight, invisible **Protocol Envelope** at runtime. This guarantees that regardless of what custom role or prompt the user writes, the agent always knows how to invoke tools, read/write the Shared Wiki, and emit valid `HandoffPayload` transitions.

---

## 2. Dynamic Agent Creation & Configuration Schema (`AgentBlueprint`)

When a user clicks **"+ Hire Employee"** or edits an existing employee, the UI populates and persists the following `AgentBlueprint` structure:

### 2.1 Complete Agent Configuration Fields

```json
{
  "agent_id": "agt_custom_01",
  "name": "Sara (Security & Auth Lead)",
  "role_key": "SECURITY_AUDITOR",
  "category_tag": "Engineering / Security",
  "avatar_config": {
    "sprite_id": "char_glasses_04",
    "desk_coords": { "x": 14, "y": 8 },
    "badge_color": "#E11D48"
  },
  "llm_config": {
    "primary_model": "anthropic/claude-sonnet-5",
    "fallback_model": "deepseek/deepseek-v4-pro",
    "temperature": 0.2,
    "max_tokens_per_turn": 8192
  },
  "user_authored_prompt": {
    "mission_and_persona": "User-written description of who this employee is, their expertise, coding standards, and personality...",
    "step_by_step_duties": "User-written list of exact responsibilities when a task arrives...",
    "constraints_and_rules": "User-written negative constraints, forbidden patterns, or style rules..."
  },
  "collaboration_topology": {
    "receives_from": [
      { "source_role": "BACKEND_DEV", "trigger": "ON_CODE_SUBMIT" },
      { "source_role": "ARCHITECT", "trigger": "ON_SPEC_READY" },
      { "source_role": "USER_DIRECT", "trigger": "MANUAL_ASSIGN" }
    ],
    "collaborates_with": [
      {
        "target_role": "BACKEND_DEV",
        "interaction_mode": "ASK_AND_ADVISE",
        "shared_files": ["src/auth/**", "ARCHITECTURE.md"]
      },
      {
        "target_role": "ARCHITECT",
        "interaction_mode": "READ_ONLY_CONSULT",
        "shared_files": ["SECURITY_POLICY.md"]
      }
    ],
    "hands_off_to": [
      {
        "condition": "APPROVED",
        "target_role": "QA_TESTER",
        "handoff_type": "SECURITY_SIGNED_OFF",
        "require_human_gate": false
      },
      {
        "condition": "VULNERABILITY_FOUND",
        "target_role": "$PREVIOUS_SENDER",
        "handoff_type": "REWORK_REQUESTED",
        "require_human_gate": false
      }
    ]
  },
  "capabilities_and_sandbox": {
    "allowed_tools": ["fs_read", "ast_search", "git_diff", "mcp_semgrep"],
    "writable_paths": ["docs/security/**", "tests/security/**"],
    "read_only_paths": ["src/**"],
    "can_spawn_subtasks": true,
    "auto_accept_from_queue": true
  }
}
```

### 2.2 Breakdown of User-Configurable Sections in the UI

| UI Tab in "Hire / Edit Employee" | What the User Configures | Why It Matters |
| :--- | :--- | :--- |
| **1. Identity & Desk** | Name, custom Role Key (e.g., `DEVOPS`, `COPYWRITER`, `DB_TUNER`), Avatar, Desk placement on the 2D floor. | Visually distinguishes the employee on the top-down office map and Kanban cards. |
| **2. Prompt & Duties (Free Text)** | Full multiline editor for the employee's persona, duties, coding conventions, and domain rules. Includes prompt version history (`v1, v2...`). | Gives the user 100% control over how the employee thinks and works without touching code. |
| **3. Collaboration & Routing** | Visual node/dropdown selector: **Who sends work to me?**, **Who do I collaborate with?**, **Where do I send finished work?** | Defines the exact office workflow edges and triggers walking/handoff animations on the 2D map. |
| **4. Model & Cost Tier** | Primary LLM, Fallback LLM, Temperature, and per-task token budget cap. | Lets the user put expensive reasoning models on critical roles and cheap fast models on routine roles. |
| **5. Tools & Path Permissions** | Checkboxes for Wasmtime/MCP tools (`Read`, `Write`, `Terminal`, `Git`, `Browser`) and folder-level `Read/Write` locks. | Prevents a newly added role (e.g., a UI Reviewer or Copywriter) from accidentally modifying backend database migrations. |

---

## 3. Inter-Agent Collaboration Mechanics (How Employees Work Together)

To support rich teamwork beyond simple linear handoffs, the engine implements **four distinct collaboration patterns** configured in `collaboration_topology`:

### 3.1 Sequential Handoff (`HANDOFF`)
* **Trigger:** Agent A completes its task and emits `status: "COMPLETED"`.
* **Execution:** The engine evaluates Agent A's `hands_off_to` rules, selects the matching `target_role`, finds an `IDLE` agent with that role (or queues it if busy), triggers the **2D Avatar Walk Animation** from Desk A to Desk B, and passes a structured `HandoffPacket`.
* **Dynamic Target Variable (`$PREVIOUS_SENDER`):** When a reviewer, tester, or auditor rejects work, routing to `$PREVIOUS_SENDER` automatically returns the task to the exact employee who submitted it, preserving full rework history.

### 3.2 Peer Consultation / Quick Question (`ASK_AND_ADVISE`)
* **Trigger:** While executing a task, Agent A needs clarification from an employee listed in its `collaborates_with` array (e.g., Frontend asks Backend: *"What exact error code does `/api/login` return on invalid OTP?"*).
* **Execution:**
  1. Agent A invokes the built-in `consult_colleague(target_role, question)` tool.
  2. Agent A enters a lightweight `WAITING_FOR_PEER` state (no rework penalty).
  3. On the 2D map, a small speech-bubble link appears between Desk A and Desk B.
  4. Agent B answers using its own system prompt and context window (without losing its current task state), and Agent A immediately resumes coding with the verified answer.

### 3.3 Co-Working on Shared Artifacts (`CO_WORK_SYNC`)
* **Trigger:** Two or more roles are configured to collaborate on a shared contract file (e.g., `ARCHITECT` and `BACKEND_DEV` co-authoring `openapi.yaml`, or `UI_DESIGNER` and `FRONTEND_DEV` co-authoring `tokens.css`).
* **Execution:** File-level advisory locks coordinate turn-taking writes, and any update to the shared file automatically injects a `WikiUpdatedNotice` into the collaborating peer's context on their next turn.

### 3.4 Escalation & Human-in-the-Loop Gate (`ESCALATE_TO_USER`)
* **Trigger:** Any `hands_off_to` rule with `require_human_gate: true`, or when `rework_count >= max_rework_cycles`.
* **Execution:** The agent walks to the **Scrum Master / CEO Desk**, raises a red alert beacon, and pauses the DAG branch until the user reviews the artifact and clicks **Approve** or provides feedback.

---

## 4. 5-Layer Runtime Prompt Assembly Pipeline

Whenever an agent wakes up to execute a turn, `office-engine` dynamically compiles its final prompt from **5 ordered layers** (structured to maximize LLM Provider Prompt Caching):

```
+-------------------------------------------------------------------+
| LAYER 1: IMMUTABLE SYSTEM PROTOCOL ENVELOPE (Cached)              |
| - Tool-calling JSON syntax & Wasmtime/MCP tool schemas            |
| - Mandatory structured HandoffOutput JSON footer format           |
| - Shared Office Wiki read/write protocol                          |
+-------------------------------------------------------------------+
| LAYER 2: USER-AUTHORED AGENT PROMPT (Cached per Agent Version)    |
| - Exact text written by the user in the Agent Prompt Editor:      |
|   [Mission & Persona] + [Step-by-Step Duties] + [Rules]           |
+-------------------------------------------------------------------+
| LAYER 3: DYNAMIC COLLABORATION ROSTER (Auto-Generated from Graph) |
| - Live list of colleagues this agent can consult or hand off to:  |
|   * Upstream sender who assigned this task                        |
|   * Peer colleagues available for `consult_colleague()`           |
|   * Valid downstream handoff targets & required exit conditions   |
+-------------------------------------------------------------------+
| LAYER 4: SHARED OFFICE MEMORY & RETRIEVED CODE CONTEXT            |
| - Pinned Wiki docs (`ARCHITECTURE.md`, `API_CONTRACTS.md`)        |
| - Top-K relevant code chunks from LanceDB AST index               |
+-------------------------------------------------------------------+
| LAYER 5: ACTIVE TASK PAYLOAD & CONVERSATION HISTORY (Dynamic)     |
| - Incoming `HandoffPacket` (requirements, diff, or bug report)    |
| - Any live `Tap-on-Shoulder` user overrides                       |
| - Current turn tool outputs & compiler/test logs                  |
+-------------------------------------------------------------------+
```

### Why Layer 3 (Dynamic Collaboration Roster) Is Critical
Because you can add, rename, or remove employees at any time, **Layer 3 is generated dynamically by the Rust engine on every task start**. If you suddenly hire a `PERFORMANCE_OPTIMIZER` and connect `BACKEND_DEV -> PERFORMANCE_OPTIMIZER -> QA_TESTER`, the Backend agent automatically sees in Layer 3:
> *"Available Downstream Targets: `PERFORMANCE_OPTIMIZER` (Name: Alex). Upon completing your implementation, hand off your artifact to `PERFORMANCE_OPTIMIZER`."*

You never have to manually rewrite other agents' prompts just because you hired or fired someone in the office!

---

## 5. Standardized Inter-Agent Handoff Envelope (`HandoffPacket`)

While the user controls the *content* and *persona* of every agent, all inter-agent deliveries are wrapped in a strict JSON `HandoffPacket` so the DAG engine, Scrum Master, and 2D animation system can route tasks deterministically:

```json
{
  "handoff_id": "hoff_9921a",
  "task_id": "tsk_104",
  "from_agent_id": "agt_backend_01",
  "route_condition": "APPROVED",
  "target_role": "SECURITY_AUDITOR",
  "executive_summary": "Implemented JWT refresh rotation and rate-limiting middleware on /auth/* endpoints.",
  "artifacts_modified": [
    {
      "path": "src/auth/jwt.rs",
      "action": "MODIFIED",
      "description": "Added asymmetric EdDSA token signing and 15-minute expiry."
    },
    {
      "path": "docs/API_CONTRACTS.md",
      "action": "MODIFIED",
      "description": "Updated 401/429 error response schemas."
    }
  ],
  "verification_evidence": {
    "commands_executed": ["cargo test auth::"],
    "exit_code": 0,
    "summary": "14/14 unit and integration tests passed."
  },
  "defect_report": null,
  "open_questions_for_next_agent": [
    "Verify whether refresh token reuse detection should revoke the entire token family immediately."
  ]
}
```

### Structured Defect Report (Used When `route_condition == "REJECTED"` / `"VULNERABILITY_FOUND"`)
When any reviewer, tester, or custom auditor rejects a deliverable and routes it back to `$PREVIOUS_SENDER`, they populate `defect_report`:

```json
{
  "defect_report": {
    "severity": "HIGH",
    "blocking_issues": [
      {
        "file": "src/auth/jwt.rs",
        "line_range": "84-92",
        "issue": "Refresh token lookup is not atomic; concurrent requests can race before invalidation.",
        "expected_fix": "Wrap token rotation in a single SQLite transaction or atomic compare-and-swap."
      }
    ],
    "reproduction_command": "cargo test auth::test_concurrent_refresh_race"
  }
}
```

---

## 6. Starter Role Blueprints (Optional & 100% Editable Templates)

To ensure a zero-friction first launch, the application ships with **importable starter templates** in `~/.virtual-office/templates/`. Users can use them as-is, rewrite their prompts completely, clone them, or build brand-new roles from a blank slate:

| Template Key | Default Upstream (`receives_from`) | Default Peers (`collaborates_with`) | Default Downstream (`hands_off_to`) | Default Tool Scope |
| :--- | :--- | :--- | :--- | :--- |
| **`PM_ANALYST`** | `USER_PROMPT` | `ARCHITECT` | `ARCHITECT` | `wiki_write`, `fs_read` |
| **`ARCHITECT`** | `PM_ANALYST` | `PM_ANALYST`, `FRONTEND_DEV`, `BACKEND_DEV` | `FRONTEND_DEV`, `BACKEND_DEV` (Parallel) | `wiki_write`, `ast_search`, `fs_read` |
| **`UI_DESIGNER`** | `PM_ANALYST`, `ARCHITECT` | `FRONTEND_DEV` | `FRONTEND_DEV` | `fs_write (styles/tokens)`, `browser_preview` |
| **`FRONTEND_DEV`** | `ARCHITECT`, `UI_DESIGNER` | `BACKEND_DEV`, `UI_DESIGNER` | `QA_TESTER` | `fs_rw (frontend/)`, `terminal_build`, `git` |
| **`BACKEND_DEV`** | `ARCHITECT` | `FRONTEND_DEV` | `QA_TESTER` | `fs_rw (backend/)`, `terminal_test`, `git` |
| **`QA_TESTER`** | `FRONTEND_DEV`, `BACKEND_DEV` | `FRONTEND_DEV`, `BACKEND_DEV` | `APPROVED -> DONE` / `REJECTED -> $PREVIOUS_SENDER` | `fs_rw (tests/)`, `terminal_test`, `browser_mcp` |
| **`SCRUM_MASTER`** | *Global Event Stream Observer* | *All Active Roles* | `USER_HUD_ALERTS` | `read_only_all`, `telemetry_query` |

---

## 7. Prompt Versioning, Import/Export & Live Editing Workflows

### 7.1 Live Prompt Editing & Version History
* Every edit made to an employee's `user_authored_prompt` or `collaboration_topology` is automatically saved as an immutable snapshot in a `agent_prompt_revisions` table (`rev_1`, `rev_2`, ...).
* If a prompt tweak causes worse performance, the user can click **"Rollback to v2"** in the Agent Inspector with one click.

### 7.2 Tap-on-Shoulder -> Permanent Rule Promotion
* When the user interrupts an employee mid-task and gives a correction (e.g., *"Always use early returns instead of nested `if/else` blocks"*), the UI displays a subtle toggle:
  * `[ ] Apply to this task only`
  * `[x] Append to this employee's permanent System Prompt`
* Checking the second option automatically appends the rule to `constraints_and_rules` in the employee's profile so they remember it across all future tasks and projects.

### 7.3 Portable Team Presets (`.office-team.json`)
* Users can export their entire custom office setup (all custom employees, their tailored prompts, model assignments, and collaboration graph edges) into a single portable `.office-team.json` file to reuse across new projects (e.g., *"My SaaS Full-Stack Team"*, *"My Rust Systems Team"*, or *"My Game Dev Team"*).
