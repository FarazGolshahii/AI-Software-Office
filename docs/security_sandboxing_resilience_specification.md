# Security, Sandboxing & System Resilience Specification (`security_and_resilience_spec.md`)

**Document ID:** `SEC-004`
**File:** `security_and_resilience_spec.md`
**Status:** Baseline v1.0
**Scope:** Capability-Based Sandboxing, Filesystem & Command Guardrails, Secret Management, Crash Recovery, Network/API Resilience, and Resource Quotas

---

## 1. Threat Model & Core Security Philosophy

Because autonomous AI agents inside `office-core` are granted the ability to read files, write source code, execute build toolchains, and invoke external MCP tools on the user's local machine, the system enforces a **Zero-Trust Execution Model**:

1. **Workspace Confinement (Strict Path Jailing):** No agent or tool may ever read, list, or mutate files outside the explicitly registered `project.workspace_path`.
2. **Least-Privilege Role Enforcement:** Each employee only receives access to the specific tools and directory glob patterns defined in their `AgentBlueprint.capabilities_and_sandbox`.
3. **Secret Isolation:** LLM API keys, OAuth tokens, and host environment secrets are stripped from all child execution environments and never logged to SQLite or token streams.
4. **Atomic Rollback & Crash Survival:** Unexpected power loss, LLM API outages, or runaway agent loops must never leave the user's repository in a corrupted state or exhaust host RAM/CPU.

---

## 2. Three-Tier Execution Sandboxing Architecture

All agent actions that interact with the local operating system are routed through `office-sandbox`, partitioned into three strict privilege tiers:

### 2.1 Tier 1: Wasmtime (WASI Preview 2) Micro-Sandbox (Default for File & AST Ops)
All file read/write/patch operations, Tree-sitter AST queries, and text searches run inside an embedded **Wasmtime** runtime rather than native Rust host I/O:
* **Capability-Based Preopened Directories:** The Wasmtime linker mounts *only* `project.workspace_path` as `/` inside the WASI guest. Symlink escapes (`ln -s /etc/passwd leak.txt`) are blocked by disabling symlink traversal outside the preopened root.
* **Sensitive Dotfile Protection:** Even inside the workspace root, the WASI virtual filesystem blocks read/write access to:
  * `.env`, `.env.*`, `*.pem`, `*.key`, `id_rsa*`
  * `.git/config` (prevents agents from tampering with remote URLs or embedded credentials)
  * `.virtual-office/daemon.json` and SQLite database files (prevents prompt-injected agents from altering their own budget limits or permissions).
* **Deterministic Resource Metering:**
  * **CPU Fuel Limit:** Every WASI tool call is assigned a finite instruction fuel budget (`50,000,000` instructions), terminating infinite regex or parsing loops in `< 100ms`.
  * **Linear Memory Cap:** Hard limit of `64 MB` RAM per WASI tool invocation.

### 2.2 Tier 2: Containerized Build & Test Sandbox (Docker / Podman — Preferred for Shell Commands)
When an agent (e.g., `QA_TESTER` or `BACKEND_DEV`) executes compiler or test commands (`cargo test`, `npm test`, `pytest`):
* **Ephemeral Container Execution:** `office-sandbox` spawns a lightweight container mounting the workspace at `/workspace`.
* **Network Egress Control:**
  * Default mode: `--network=none` (completely air-gapped during test execution).
  * Dependency install mode (`npm install`, `cargo fetch`): Explicitly gated by role capability (`allow_package_network: true`) and restricted via DNS allowlist to official registries (`registry.npmjs.org`, `crates.io`, `pypi.org`).
* **Cgroup Resource Ceilings:** `--memory=1024m --memory-swap=1024m --cpus=2.0 --pids-limit=256` (prevents fork bombs or memory-leaking test suites from freezing the user's macOS/Windows host).

### 2.3 Tier 3: Host OS-Restricted Subprocess Jail (Fallback When Docker Is Absent)
If the user does not have Docker installed, `office-sandbox` executes approved build commands directly on the host OS under strict containment:
* **Environment Scrubbing (`env_clear()`):** Child processes start with an empty environment and receive *only* safe toolchain variables (`PATH`, `HOME` pointing to an isolated temp dir, `CARGO_HOME`, `NPM_CONFIG_CACHE`, `LANG=en_US.UTF-8`). All host keys (`AWS_*`, `OPENAI_API_KEY`, `SSH_AUTH_SOCK`, `GITHUB_TOKEN`) are purged.
* **Process Group Termination:**
  * **macOS / Linux:** Spawned in a new process group (`setsid` / `setpgid`). On timeout (`120s`) or user pause, `SIGKILL` is sent to `-pgid`, reaping all orphaned child processes (`node`, `rustc`, `python`).
  * **Windows:** Assigned to a Win32 **Job Object** (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`), guaranteeing instant cleanup of the entire process tree.

---

## 3. Command Allowlist, Denylist & Approval Policy

Every shell command requested by an agent passes through a deterministic AST/shell parser (`brush-parser` / `shlex`) before execution:

### 3.1 Command Policy Matrix

| Policy Category | Examples | Handling Behavior |
| :--- | :--- | :--- |
| **Auto-Approved (Safe Toolchains)** | `cargo check`, `cargo test`, `npm run build`, `npm test`, `pytest`, `go test`, `tsc --noEmit` | Executed immediately inside Tier 2/3 sandbox within role permissions. |
| **Gated (Requires CEO Approval)** | `npm install <pkg>`, `cargo add <crate>`, `pip install <pkg>`, `rm -rf <subdir>` | Task pauses (`PAUSED_HITL`) and prompts CEO: *"Agent wants to install package X. Approve?"* |
| **Hard Blocked (Zero-Tolerance Denylist)** | `sudo`, `su`, `curl \| bash`, `wget`, `ssh`, `scp`, `chmod 777`, `mkfs`, `dd`, `regedit`, `powershell -EncodedCommand`, `git push --force` | Immediately rejected with `ERR_SANDBOX_VIOLATION`; logged as a security alert in Scrum Master feed. |

* **Chaining & Subshell Inspection:** Commands containing pipes (`|`), command substitutions (`$(...)` or backticks), or redirections (`> /outside/path`) are recursively parsed; if any sub-command violates the allowlist, the entire invocation is blocked.

---

## 4. Credential & Secret Management

1. **OS Native Keychain Integration:**
   * All provider API keys (OpenRouter, Anthropic, OpenAI, Custom Endpoints) are stored exclusively in **macOS Keychain** or **Windows Credential Manager** via the `keyring` crate.
   * SQLite stores only a logical reference ID (e.g., `key_ref: "openrouter_default"`).
2. **Real-Time Output Secret Redaction:**
   * Before any `TokenStreamChunk`, tool stdout, or error log is written to SQLite or broadcast over `wire_protocol`, a compiled Aho-Corasick / Regex scrubber masks accidental secret patterns (`sk-...`, `Bearer ...`, private key headers) with `[REDACTED_SECRET]`.

---

## 5. Git Isolation & Atomic Workspace Protection

To guarantee that autonomous agents can never destroy the user's existing work or corrupt repository history:

1. **Dedicated Integration & Task Branches:**
   * Upon opening a project, `office-daemon` verifies Git initialization and creates an isolated integration branch: `ai-office/<project-slug>`.
   * Each active task runs on its own short-lived branch: `ai-office/task-<task_id>`.
   * Agents are strictly forbidden from running `git push`, `git checkout main`, or `git reset --hard` outside their task branch.
2. **Pre-Turn Snapshot Checkpoints:**
   * Before an agent executes file mutations, `office-engine` records the current Git tree hash (`git write-tree`). If an agent corrupts files or the user clicks **"Undo Last Agent Turn"**, the workspace restores the exact tree snapshot in `< 10ms`.

---

## 6. Fault Tolerance, Failure Matrix & Crash Recovery

`office-daemon` is engineered to recover gracefully from network drops, provider outages, infinite agent loops, and sudden host crashes:

### 6.1 Failure & Recovery Matrix

| Failure Scenario | Detection Mechanism | Automated Recovery Strategy |
| :--- | :--- | :--- |
| **LLM Rate Limit (`HTTP 429`) or Outage (`502/503`)** | HTTP status & stream timeout monitor (`30s` first-byte timeout) | Exponential backoff with jitter (`1s, 2s, 4s`). After 3 failed retries, automatically switches to the agent's `fallback_model` and notifies Scrum Master. |
| **Malformed Tool Call / Invalid JSON** | Schema validator in `office-engine` | Injects exact validation error message back into the agent's turn (`retry_count <= 3`) so the model self-corrects without failing the task. |
| **Infinite QA <-> Coder Rework Loop** | `task.rework_count >= max_rework_cycles` (default `3`) | Halts automatic routing, transitions task to `BLOCKED`, and raises a high-priority Scrum Master alert requesting CEO intervention. |
| **Sudden App / OS Crash (Power Loss)** | Startup check detects `status = 'ACTIVE'` project with unclosed `EXECUTING` tasks in SQLite | SQLite WAL recovers transaction integrity automatically; `EXECUTING` tasks reset cleanly to `READY` (or `PAUSED_HITL` if dirty uncommitted changes exist) for safe resumption. |
| **Runaway Memory / CPU in Child Process** | Background watchdog polling every `1s` | Kills offending child process group immediately when RSS memory or wall-clock limit is breached; reports `OOM / Timeout` diagnostic to the agent. |
| **Host Disk Space Low (`< 500 MB`)** | Pre-write disk free space check | Pauses all active agents (`PAUSED_HITL`) and alerts the CEO before any SQLite or workspace write can fail mid-stream. |

---

## 7. Resource Quotas & Concurrency Guardrails

To keep the desktop experience ultra-lightweight even when the user hires 15+ employees:

* **Max Concurrent LLM Streams (`max_active_streams`):** Configurable semaphore (default: `4` simultaneous HTTP/2 streams). Additional `READY` tasks wait cleanly in queue (`WAITING_SLOT`) without saturating network bandwidth or local CPU.
* **Max Concurrent Build Sandboxes (`max_build_runners`):** Hard semaphore of `2` simultaneous compiler/test runners so parallel `cargo build` or `npm test` jobs never thrash host disk I/O or CPU cores.
* **Log & Telemetry Retention:** Raw tool outputs older than `7 days` are automatically vacuumed from SQLite while preserving structured `handoffs`, `token_ledger` accounting, and `Shared Wiki` artifacts indefinitely.
