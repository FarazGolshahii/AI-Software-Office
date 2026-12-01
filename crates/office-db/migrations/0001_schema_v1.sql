-- office-core schema v1.
-- technical_prd.md §6.1 plus the amendments in implementation_plan.md §4.1 and ADR-0003 … ADR-0006, 0013, 0017, 0019.
--
-- The daemon sets these on every connection (office-db `Db::open`):
--   PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; PRAGMA busy_timeout = 5000; PRAGMA foreign_keys = ON;
-- and `PRAGMA auto_vacuum = INCREMENTAL` once, before this file runs, so the 7-day tool-log vacuum returns space.
-- Timestamps are Unix epoch milliseconds. IDs are prefixed ULIDs unless noted. Booleans are 0/1.

-- Projects ---------------------------------------------------------------------------------------

CREATE TABLE projects (
    id               TEXT PRIMARY KEY,
    name             TEXT NOT NULL,
    slug             TEXT NOT NULL UNIQUE,              -- integration branch ai-office/<slug>
    workspace_path   TEXT NOT NULL,
    brief            TEXT NOT NULL DEFAULT '',
    status           TEXT NOT NULL CHECK (status IN ('DRAFT', 'ACTIVE', 'PAUSED', 'COMPLETED', 'ARCHIVED')),
    phase            TEXT NOT NULL DEFAULT 'DISCOVERY'
                     CHECK (phase IN ('DISCOVERY', 'BLUEPRINT', 'BUILD', 'VERIFY', 'DELIVER')),
    budget_limit_usd REAL NOT NULL DEFAULT 10.0 CHECK (budget_limit_usd >= 0),
    spent_usd        REAL NOT NULL DEFAULT 0.0 CHECK (spent_usd >= 0),
    created_at       INTEGER NOT NULL,
    updated_at       INTEGER NOT NULL,
    started_at       INTEGER,
    completed_at     INTEGER
);
-- One live project per workspace; archived and delivered ones may share the folder.
CREATE UNIQUE INDEX projects_live_workspace ON projects(workspace_path) WHERE status IN ('DRAFT', 'ACTIVE', 'PAUSED');

CREATE TABLE project_settings (
    project_id              TEXT PRIMARY KEY REFERENCES projects(id) ON DELETE CASCADE,
    gate_after_requirements INTEGER NOT NULL DEFAULT 0 CHECK (gate_after_requirements IN (0, 1)),
    gate_after_blueprint    INTEGER NOT NULL DEFAULT 1 CHECK (gate_after_blueprint IN (0, 1)),
    gate_before_delivery    INTEGER NOT NULL DEFAULT 0 CHECK (gate_before_delivery IN (0, 1)),
    budget_daily_usd        REAL CHECK (budget_daily_usd IS NULL OR budget_daily_usd > 0),
    warn_fraction           REAL NOT NULL DEFAULT 0.8 CHECK (warn_fraction > 0 AND warn_fraction < 1),
    max_rework_cycles       INTEGER NOT NULL DEFAULT 3 CHECK (max_rework_cycles >= 1),
    merge_after_qa          INTEGER NOT NULL DEFAULT 1 CHECK (merge_after_qa IN (0, 1)),
    snapshot_each_turn      INTEGER NOT NULL DEFAULT 1 CHECK (snapshot_each_turn IN (0, 1)),
    updated_at              INTEGER NOT NULL
);

-- Agents (the office staff) ----------------------------------------------------------------------

CREATE TABLE agents (
    id                 TEXT PRIMARY KEY,
    project_id         TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    name               TEXT NOT NULL,
    title              TEXT NOT NULL,                   -- "Security & Auth Lead"
    role               TEXT NOT NULL                    -- free-form role key (ADR-0006)
                       CHECK (role GLOB '[A-Z]*' AND role NOT GLOB '*[^A-Z0-9_]*'),
    category_tag       TEXT,                            -- "Engineering / Security"
    system_prompt      TEXT NOT NULL,                   -- layer 2 of the current revision, kept for readers of the PRD schema
    primary_model      TEXT NOT NULL,
    fallback_model     TEXT,
    avatar_sprite      TEXT NOT NULL,                   -- appearance catalogue id (avatar_config.sprite_id)
    avatar_tint        TEXT NOT NULL,                   -- identity colour; #26304D is reserved for SCRUM_MASTER
    desk_slot          TEXT NOT NULL,                   -- FloorLayout slot id (A1 … B4, E1 …) or BOARD for the Scrum Master
    desk_x             REAL NOT NULL,                   -- desk origin in Office-Iso tile units
    desk_y             REAL NOT NULL,
    state              TEXT NOT NULL CHECK (state IN ('IDLE', 'MOVING', 'THINKING', 'CODING', 'TESTING',
                                                      'WAITING_FOR_PEER', 'WAITING_SLOT', 'PAUSED_HITL',
                                                      'BLOCKED', 'FROZEN')),
    frozen_reason      TEXT CHECK (frozen_reason IN ('BENCHED', 'BUDGET_CAP', 'DISK_LOW', 'PAUSED')),
    is_fixed           INTEGER NOT NULL DEFAULT 0 CHECK (is_fixed IN (0, 1)),   -- cannot be benched or dismissed
    current_task_id    TEXT,                            -- tasks.id; not an FK, to avoid a reference cycle
    current_rev        INTEGER NOT NULL DEFAULT 1,
    allowed_tools_json TEXT NOT NULL DEFAULT '[]',
    created_at         INTEGER NOT NULL,
    dismissed_at       INTEGER,
    CHECK ((state = 'FROZEN') = (frozen_reason IS NOT NULL))
);
CREATE UNIQUE INDEX agents_active_name ON agents(project_id, name) WHERE dismissed_at IS NULL;
CREATE UNIQUE INDEX agents_active_desk ON agents(project_id, desk_slot) WHERE dismissed_at IS NULL;

-- Immutable AgentBlueprint snapshots (agent_prompts_and_sop.md §2.1, §7.1).
CREATE TABLE agent_prompt_revisions (
    agent_id       TEXT NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
    rev            INTEGER NOT NULL CHECK (rev >= 1),
    blueprint_json TEXT NOT NULL,
    note           TEXT NOT NULL DEFAULT '',
    source         TEXT NOT NULL CHECK (source IN ('TEMPLATE', 'EDIT', 'TAP_RULE', 'ROLLBACK', 'IMPORT')),
    created_at     INTEGER NOT NULL,
    PRIMARY KEY (agent_id, rev)
) WITHOUT ROWID;

-- Tasks and the DAG ---------------------------------------------------------------------------------

CREATE TABLE tasks (
    id                       TEXT PRIMARY KEY,
    project_id               TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    seq                      INTEGER NOT NULL CHECK (seq > 0),                -- display key TSK-<seq>
    parent_task_id           TEXT REFERENCES tasks(id),
    kind                     TEXT NOT NULL DEFAULT 'WORK' CHECK (kind IN ('WORK', 'GATE')),   -- ADR-0013
    phase                    TEXT NOT NULL CHECK (phase IN ('DISCOVERY', 'BLUEPRINT', 'BUILD', 'VERIFY', 'DELIVER')),
    title                    TEXT NOT NULL,
    description              TEXT NOT NULL,
    assigned_role            TEXT NOT NULL,                                   -- author role key, or CEO for gates
    holder_role              TEXT NOT NULL,                                   -- role responsible now (reviewer while IN_REVIEW)
    assigned_agent_id        TEXT REFERENCES agents(id) ON DELETE SET NULL,
    previous_sender_id       TEXT REFERENCES agents(id) ON DELETE SET NULL,   -- $PREVIOUS_SENDER
    status                   TEXT NOT NULL CHECK (status IN ('BACKLOG', 'READY', 'ASSIGNED', 'EXECUTING', 'PAUSED_HITL',
                                                             'IN_REVIEW', 'REJECTED_REWORK', 'BLOCKED', 'DONE')),
    priority                 INTEGER NOT NULL DEFAULT 2 CHECK (priority BETWEEN 1 AND 3),
    board_rank               TEXT NOT NULL,                                   -- fractional index within a column
    rework_count             INTEGER NOT NULL DEFAULT 0 CHECK (rework_count >= 0),
    git_branch               TEXT,
    acceptance_criteria_json TEXT NOT NULL DEFAULT '[]',                      -- [{id, text, status}]
    progress_json            TEXT,                                            -- report_progress (ADR-0017)
    spend_cap_usd            REAL CHECK (spend_cap_usd IS NULL OR spend_cap_usd > 0),
    spent_usd                REAL NOT NULL DEFAULT 0 CHECK (spent_usd >= 0),
    created_at               INTEGER NOT NULL,
    updated_at               INTEGER NOT NULL,
    started_at               INTEGER,
    completed_at             INTEGER,
    UNIQUE (project_id, seq)
);
CREATE INDEX tasks_board ON tasks(project_id, status, board_rank);
CREATE INDEX tasks_agent ON tasks(assigned_agent_id) WHERE assigned_agent_id IS NOT NULL;

CREATE TABLE task_dependencies (
    task_id            TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
    depends_on_task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
    PRIMARY KEY (task_id, depends_on_task_id),
    CHECK (task_id <> depends_on_task_id)
) WITHOUT ROWID;
CREATE INDEX task_dependencies_reverse ON task_dependencies(depends_on_task_id);

-- Turns, handoffs, consults and directives -------------------------------------------------------------

CREATE TABLE turns (
    id            TEXT PRIMARY KEY,
    task_id       TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
    agent_id      TEXT NOT NULL REFERENCES agents(id),
    model_id      TEXT NOT NULL,
    started_at    INTEGER NOT NULL,
    ended_at      INTEGER,
    snapshot_tree TEXT,                                  -- git tree hash taken before the turn
    files_json    TEXT NOT NULL DEFAULT '[]',            -- [{path, action, added, removed, lease}]
    outcome       TEXT CHECK (outcome IN ('COMPLETED', 'HANDOFF', 'INTERRUPTED', 'FAILED', 'UNDONE')),
    cost_usd      REAL NOT NULL DEFAULT 0 CHECK (cost_usd >= 0)
);
CREATE INDEX turns_task ON turns(task_id, started_at);
CREATE INDEX turns_agent ON turns(agent_id, started_at);

CREATE TABLE handoffs (
    id                  TEXT PRIMARY KEY,
    project_id          TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    task_id             TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
    from_agent_id       TEXT REFERENCES agents(id),
    to_agent_id         TEXT REFERENCES agents(id),
    handoff_type        TEXT NOT NULL,                   -- open (ADR-0005)
    route_condition     TEXT NOT NULL,
    summary             TEXT NOT NULL,
    artifact_paths_json TEXT NOT NULL,
    packet_json         TEXT NOT NULL,                   -- full HandoffPacket
    created_at          INTEGER NOT NULL
);
CREATE INDEX handoffs_task ON handoffs(task_id, created_at);

-- Packets waiting for a downstream task (delivered when it starts: prompt layer 5).
CREATE TABLE task_inbox (
    task_id    TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
    handoff_id TEXT NOT NULL REFERENCES handoffs(id) ON DELETE CASCADE,
    PRIMARY KEY (task_id, handoff_id)
) WITHOUT ROWID;

CREATE TABLE consults (
    id            TEXT PRIMARY KEY,
    project_id    TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    from_agent_id TEXT NOT NULL REFERENCES agents(id),
    to_agent_id   TEXT NOT NULL REFERENCES agents(id),
    task_id       TEXT REFERENCES tasks(id) ON DELETE SET NULL,
    question      TEXT NOT NULL,
    answer        TEXT,
    asked_at      INTEGER NOT NULL,
    answered_at   INTEGER,
    cost_usd      REAL NOT NULL DEFAULT 0 CHECK (cost_usd >= 0)
);

CREATE TABLE directives (
    id          TEXT PRIMARY KEY,
    agent_id    TEXT NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
    task_id     TEXT REFERENCES tasks(id) ON DELETE SET NULL,
    text        TEXT NOT NULL,
    scope       TEXT NOT NULL CHECK (scope IN ('TASK', 'RULE')),    -- ADR-0012
    created_rev INTEGER,                                            -- revision saved when scope = RULE
    created_at  INTEGER NOT NULL,
    CHECK (scope = 'TASK' OR created_rev IS NOT NULL)
);

-- Money --------------------------------------------------------------------------------------------

CREATE TABLE token_ledger (
    id                INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id        TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    agent_id          TEXT NOT NULL REFERENCES agents(id),
    task_id           TEXT REFERENCES tasks(id),
    turn_id           TEXT REFERENCES turns(id),
    purpose           TEXT NOT NULL DEFAULT 'TURN'
                      CHECK (purpose IN ('TURN', 'CONSULT', 'STANDUP', 'PRECHECK', 'EMBEDDING')),
    model_id          TEXT NOT NULL,
    is_fallback       INTEGER NOT NULL DEFAULT 0 CHECK (is_fallback IN (0, 1)),
    prompt_tokens     INTEGER NOT NULL CHECK (prompt_tokens >= 0),
    cached_tokens     INTEGER NOT NULL DEFAULT 0 CHECK (cached_tokens >= 0),
    completion_tokens INTEGER NOT NULL CHECK (completion_tokens >= 0),
    cost_usd          REAL NOT NULL CHECK (cost_usd >= 0),
    timestamp         INTEGER NOT NULL
);
CREATE INDEX token_ledger_project_time ON token_ledger(project_id, timestamp);

CREATE TABLE model_pricing (
    model_id              TEXT PRIMARY KEY,               -- e.g. anthropic/claude-sonnet-5
    provider_kind         TEXT NOT NULL CHECK (provider_kind IN ('OPENROUTER', 'ANTHROPIC', 'OPENAI_COMPATIBLE', 'OLLAMA')),
    input_per_mtok        REAL NOT NULL CHECK (input_per_mtok >= 0),
    cached_input_per_mtok REAL NOT NULL CHECK (cached_input_per_mtok >= 0),
    output_per_mtok       REAL NOT NULL CHECK (output_per_mtok >= 0),
    updated_at            INTEGER NOT NULL,
    source                TEXT NOT NULL DEFAULT 'SEED' CHECK (source IN ('SEED', 'USER'))
) WITHOUT ROWID;

-- Decisions, alerts and the event log ---------------------------------------------------------------

CREATE TABLE approvals (
    id              TEXT PRIMARY KEY,
    project_id      TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    task_id         TEXT REFERENCES tasks(id) ON DELETE CASCADE,
    agent_id        TEXT REFERENCES agents(id) ON DELETE SET NULL,
    kind            TEXT NOT NULL CHECK (kind IN ('GATE', 'ROUTE_GATE', 'PACKAGE_INSTALL', 'DELETE_DIR', 'COMMAND',
                                                  'QUESTION', 'SPEND_CAP', 'MCP_TOOL')),
    payload_json    TEXT NOT NULL,
    status          TEXT NOT NULL DEFAULT 'PENDING'
                    CHECK (status IN ('PENDING', 'APPROVED_ONCE', 'APPROVED_ALWAYS', 'DENIED', 'ANSWERED',
                                      'SENT_BACK', 'EXPIRED')),
    resolution_json TEXT,
    created_at      INTEGER NOT NULL,
    resolved_at     INTEGER
);
CREATE INDEX approvals_pending ON approvals(project_id) WHERE status = 'PENDING';

-- "Always allow installs for Frontend on this project" (Alerts artboard).
CREATE TABLE standing_permissions (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    role_key   TEXT NOT NULL,
    kind       TEXT NOT NULL CHECK (kind IN ('PACKAGE_INSTALL', 'DELETE_DIR', 'COMMAND', 'MCP_TOOL')),
    pattern    TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    UNIQUE (project_id, role_key, kind, pattern)
);

CREATE TABLE alerts (
    id           TEXT PRIMARY KEY,
    project_id   TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    severity     TEXT NOT NULL CHECK (severity IN ('CRITICAL', 'NEEDS_YOU', 'WARNING', 'SECURITY', 'INFO')),
    alert_type   TEXT NOT NULL,                          -- FAILURE_LOOP, BOTTLENECK, IDLE_STARVATION, BUDGET_SOFT_CAP, …
    title        TEXT NOT NULL,
    message      TEXT NOT NULL,
    actions_json TEXT NOT NULL DEFAULT '[]',             -- at most two suggested actions (DS-Product ScrumAlert)
    details_json TEXT,                                   -- defect block, command, error code, …
    task_id      TEXT REFERENCES tasks(id) ON DELETE SET NULL,
    agent_id     TEXT REFERENCES agents(id) ON DELETE SET NULL,
    approval_id  TEXT REFERENCES approvals(id) ON DELETE SET NULL,
    status       TEXT NOT NULL DEFAULT 'OPEN' CHECK (status IN ('OPEN', 'RESOLVED', 'DISMISSED')),
    dedupe_key   TEXT NOT NULL,
    created_at   INTEGER NOT NULL,
    resolved_at  INTEGER
);
CREATE UNIQUE INDEX alerts_open_dedupe ON alerts(project_id, dedupe_key) WHERE status = 'OPEN';
CREATE INDEX alerts_dedupe_time ON alerts(project_id, dedupe_key, created_at);

-- Activity feed, history, standup input, DECISION_LOG source and the WebSocket replay buffer.
CREATE TABLE events (
    seq          INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id   TEXT REFERENCES projects(id) ON DELETE CASCADE,   -- NULL for app-wide events
    ts           INTEGER NOT NULL,
    kind         TEXT NOT NULL,                                    -- ServerEvent type name
    actor        TEXT NOT NULL,                                    -- agent id, 'user' or 'system'
    payload_json TEXT NOT NULL
);
CREATE INDEX events_project_seq ON events(project_id, seq);

-- Shared library ---------------------------------------------------------------------------------------

CREATE TABLE wiki_docs (
    id             TEXT PRIMARY KEY,
    project_id     TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    path           TEXT NOT NULL,                        -- workspace-relative, e.g. docs/API_CONTRACTS.md
    title          TEXT NOT NULL,
    group_key      TEXT NOT NULL CHECK (group_key IN ('PINNED', 'DESIGN', 'DECISIONS', 'OTHER')),
    pinned         INTEGER NOT NULL DEFAULT 0 CHECK (pinned IN (0, 1)),
    status_kind    TEXT NOT NULL DEFAULT 'NEUTRAL' CHECK (status_kind IN ('APPROVED', 'GATE_APPROVED', 'DRAFT', 'NEUTRAL')),
    status_text    TEXT NOT NULL DEFAULT '',
    owner_agent_id TEXT REFERENCES agents(id) ON DELETE SET NULL,
    current_rev    TEXT NOT NULL,
    updated_at     INTEGER NOT NULL,
    UNIQUE (project_id, path)
);

CREATE TABLE wiki_revisions (
    doc_id      TEXT NOT NULL REFERENCES wiki_docs(id) ON DELETE CASCADE,
    rev_label   TEXT NOT NULL,                           -- v1, v2, "v3 draft", auto
    note        TEXT NOT NULL DEFAULT '',
    author_id   TEXT,                                    -- agent id or 'user'
    content_sha TEXT NOT NULL,
    content     TEXT NOT NULL DEFAULT '',                -- the text at this revision, for the version picker
    created_at  INTEGER NOT NULL,
    PRIMARY KEY (doc_id, rev_label)
) WITHOUT ROWID;

CREATE TABLE doc_reads (
    id       INTEGER PRIMARY KEY AUTOINCREMENT,
    doc_id   TEXT NOT NULL REFERENCES wiki_docs(id) ON DELETE CASCADE,
    agent_id TEXT NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
    reason   TEXT NOT NULL,                              -- "Task start · TSK-111", "Consult: …"
    at       INTEGER NOT NULL
);

-- Providers, policy, settings and raw tool output --------------------------------------------------

CREATE TABLE providers (
    id             TEXT PRIMARY KEY,
    kind           TEXT NOT NULL CHECK (kind IN ('OPENROUTER', 'ANTHROPIC', 'OPENAI_COMPATIBLE', 'OLLAMA')),
    display_name   TEXT NOT NULL,
    base_url       TEXT NOT NULL,
    key_ref        TEXT,                                 -- keychain entry name; the key never touches this database
    status         TEXT NOT NULL DEFAULT 'NOT_CONNECTED' CHECK (status IN ('CONNECTED', 'NOT_CONNECTED', 'FOUND', 'ERROR')),
    models_json    TEXT NOT NULL DEFAULT '[]',
    last_tested_at INTEGER
);

CREATE TABLE command_policy (
    id      INTEGER PRIMARY KEY AUTOINCREMENT,
    tier    TEXT NOT NULL CHECK (tier IN ('ALLOW', 'ASK', 'DENY')),
    pattern TEXT NOT NULL,
    locked  INTEGER NOT NULL DEFAULT 0 CHECK (locked IN (0, 1)),
    source  TEXT NOT NULL DEFAULT 'SEED' CHECK (source IN ('SEED', 'USER')),
    UNIQUE (tier, pattern),
    CHECK (tier <> 'DENY' OR locked = 1)                 -- the deny list is locked (security spec §3.1)
);

CREATE TABLE app_settings (
    key        TEXT PRIMARY KEY,
    value_json TEXT NOT NULL,
    updated_at INTEGER NOT NULL
) WITHOUT ROWID;

CREATE TABLE tool_logs (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    turn_id    TEXT NOT NULL REFERENCES turns(id) ON DELETE CASCADE,
    tool       TEXT NOT NULL,
    stdout     TEXT NOT NULL DEFAULT '',                 -- redacted before insert
    stderr     TEXT NOT NULL DEFAULT '',
    exit_code  INTEGER,
    created_at INTEGER NOT NULL
);
CREATE INDEX tool_logs_created ON tool_logs(created_at);   -- 7-day vacuum
CREATE INDEX tool_logs_turn ON tool_logs(turn_id);

-- Seeds ------------------------------------------------------------------------------------------------

-- Command policy matrix (security spec §3.1). Patterns are command prefixes; `<arg>` matches one word.
INSERT INTO command_policy (tier, pattern, locked) VALUES
    ('ALLOW', 'cargo check', 0), ('ALLOW', 'cargo test', 0), ('ALLOW', 'cargo build', 0), ('ALLOW', 'cargo clippy', 0),
    ('ALLOW', 'cargo fmt', 0), ('ALLOW', 'npm run build', 0), ('ALLOW', 'npm test', 0), ('ALLOW', 'npm run test', 0),
    ('ALLOW', 'npm run lint', 0), ('ALLOW', 'pnpm test', 0), ('ALLOW', 'pnpm run build', 0), ('ALLOW', 'yarn test', 0),
    ('ALLOW', 'npx tsc --noEmit', 0), ('ALLOW', 'tsc --noEmit', 0), ('ALLOW', 'node --test', 0),
    ('ALLOW', 'pytest', 0), ('ALLOW', 'python -m pytest', 0), ('ALLOW', 'go test', 0), ('ALLOW', 'go build', 0),
    ('ALLOW', 'go vet', 0),
    ('ASK', 'npm install <pkg>', 0), ('ASK', 'npm i <pkg>', 0), ('ASK', 'pnpm add <pkg>', 0), ('ASK', 'yarn add <pkg>', 0),
    ('ASK', 'cargo add <crate>', 0), ('ASK', 'pip install <pkg>', 0), ('ASK', 'go get <pkg>', 0), ('ASK', 'rm -rf <dir>', 0),
    ('DENY', 'sudo', 1), ('DENY', 'su', 1), ('DENY', 'curl | bash', 1), ('DENY', 'curl | sh', 1), ('DENY', 'wget', 1),
    ('DENY', 'curl', 1), ('DENY', 'ssh', 1), ('DENY', 'scp', 1), ('DENY', 'sftp', 1), ('DENY', 'nc', 1), ('DENY', 'ncat', 1),
    ('DENY', 'telnet', 1), ('DENY', 'chmod 777', 1), ('DENY', 'mkfs', 1), ('DENY', 'dd', 1), ('DENY', 'regedit', 1),
    ('DENY', 'reg', 1), ('DENY', 'powershell -EncodedCommand', 1), ('DENY', 'pwsh -EncodedCommand', 1),
    ('DENY', 'Invoke-WebRequest', 1), ('DENY', 'Invoke-Expression', 1), ('DENY', 'iwr', 1), ('DENY', 'iex', 1),
    ('DENY', 'git push', 1), ('DENY', 'git push --force', 1), ('DENY', 'git checkout main', 1),
    ('DENY', 'git checkout master', 1), ('DENY', 'git reset --hard', 1), ('DENY', 'git remote', 1),
    ('DENY', 'git config', 1), ('DENY', 'shutdown', 1), ('DENY', 'reboot', 1), ('DENY', 'format', 1);

-- Defaults from the specs and the Settings artboard.
INSERT INTO app_settings (key, value_json, updated_at) VALUES
    ('max_active_streams', '4', 0),
    ('max_build_runners', '2', 0),
    ('container_limits', '{"memory_mb":1024,"cpus":2,"pids":256}', 0),
    ('subprocess_timeout_s', '120', 0),
    ('subprocess_memory_mb', '1024', 0),
    ('package_registries', '["registry.npmjs.org","crates.io","pypi.org"]', 0),
    ('provider_backoff_s', '[1,2,4]', 0),
    ('first_byte_timeout_s', '30', 0),
    ('low_disk_mb', '500', 0),
    ('tool_log_retention_days', '7', 0),
    ('redact_secrets', 'true', 0),
    ('keep_working_on_close', 'true', 0),
    ('theme', '"system"', 0),
    ('active_project_id', 'null', 0);

-- Pricing (USD per million tokens) for the models the design uses. Editable in Settings; these values
-- reproduce the golden scenario's ledger (fixtures/saas_mvp).
INSERT INTO model_pricing (model_id, provider_kind, input_per_mtok, cached_input_per_mtok, output_per_mtok, updated_at) VALUES
    ('anthropic/claude-sonnet-5', 'OPENROUTER', 2.00, 0.25, 12.40, 0),
    ('deepseek/deepseek-v4', 'OPENROUTER', 0.50, 0.05, 5.80, 0),
    ('deepseek/deepseek-v4-pro', 'OPENROUTER', 0.60, 0.15, 4.80, 0),
    ('google/gemini-flash-lite', 'OPENROUTER', 0.12, 0.03, 0.50, 0),
    ('claude-sonnet-5', 'ANTHROPIC', 2.00, 0.25, 12.40, 0);
