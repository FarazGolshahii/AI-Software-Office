//! The 5-layer runtime prompt (`agent_prompts_and_sop.md` §4, plan P1.7), in a stable order so
//! provider prompt caching works: layers 1, 2 and 4 are cache breakpoints; layer 3 (the live
//! roster) and layer 5 (the task) change.
//!
//! 1. Immutable protocol envelope: how to use tools, the handoff contract, the wiki protocol.
//! 2. The user-authored prompt of the agent's current revision.
//! 3. The collaboration roster, regenerated at every task start from the current team.
//! 4. Pinned shared documents (code chunks join in P4.1).
//! 5. The task payload: brief, task, criteria, incoming packets, defects, directives, notices.

use office_llm::{SystemBlock, ToolSpec};
use office_protocol::*;
use serde_json::{Value, json};

/// Characters kept per pinned document, and in total (layer 4).
const DOC_LIMIT: usize = 6_000;
const DOCS_TOTAL: usize = 24_000;

/// Layer 1: the protocol envelope every agent gets, whatever its role.
pub const ENVELOPE: &str = "# How the office works (protocol, read carefully)

You are one employee of a virtual software office. A team of AI colleagues builds software for the CEO (a person) inside one shared Git worktree. The office engine routes work between you, enforces a sandbox, and records every step.

## Working rules
- Work only on the task in the latest task message. Paths are relative to the workspace root (e.g. `src/app.ts`); never use absolute or `..` paths.
- Use the tools. Read before you edit. Prefer `fs_patch` with a unified diff for small changes to existing files and `fs_write` for new files or full rewrites.
- Shell commands go through `sandbox_exec`: plain commands only (lists, pipes and redirects into the workspace are fine; `$(...)`, `$VAR`, background jobs and inline interpreters such as `bash -c` are not). There is no network. Installing packages, deleting folders and unknown programs need the CEO's approval; you will wait while they decide. Some commands are blocked outright.
- Never run git commands that change history; the office commits your files to your task branch when you hand off.
- Secrets are hidden from you. Never print, invent or ask for credentials.
- If a decision is truly the CEO's, ask with `ask_ceo`. If a colleague knows the answer, ask them with `consult_colleague` instead.
- Report progress with `report_progress` when you start and as you finish each step (steps, the current step, acceptance-criteria status). The CEO watches it.
- Shared documents live in `docs/`. Read them with `wiki_read`; write them with `wiki_write` (it records a revision and tells colleagues who share the file).

## Finishing
Finish every task with exactly one `submit_handoff` call. Its `route_condition` must be one of the conditions listed in the tool, and decides where the work goes next. Include the files you changed, what you ran to verify them, and open questions for the next person. When you reject someone's work, include a `defect_report` with every blocking issue and the reproduction command. The office checks the handoff; if it is invalid you get the error and can fix it.

If you are unable to call tools, end your final message with a fenced ```json block holding {\"submit_handoff\": { ... }} with the same fields.";

/// Built-in tool names the engine implements.
pub mod names {
    pub const FS_READ: &str = "fs_read";
    pub const FS_WRITE: &str = "fs_write";
    pub const FS_PATCH: &str = "fs_patch";
    pub const FS_LIST: &str = "fs_list";
    pub const FS_DELETE: &str = "fs_delete";
    pub const AST_SYMBOLS: &str = "ast_symbols";
    pub const AST_SEARCH: &str = "ast_search";
    pub const GIT_DIFF: &str = "git_diff";
    pub const GIT_STATUS: &str = "git_status";
    pub const SANDBOX_EXEC: &str = "sandbox_exec";
    pub const WIKI_READ: &str = "wiki_read";
    pub const WIKI_WRITE: &str = "wiki_write";
    pub const CODE_SEARCH: &str = "code_search";
    pub const CONSULT: &str = "consult_colleague";
    pub const REPORT_PROGRESS: &str = "report_progress";
    pub const ASK_CEO: &str = "ask_ceo";
    pub const SUBMIT_HANDOFF: &str = "submit_handoff";
}

fn spec(name: &str, description: &str, parameters: Value) -> ToolSpec {
    ToolSpec {
        name: name.to_owned(),
        description: description.to_owned(),
        parameters,
    }
}

/// Which tools a blueprint's capability names unlock.
pub fn tool_names(caps: &Capabilities, has_peers: bool) -> Vec<&'static str> {
    use names::*;
    let mut out: Vec<&'static str> = vec![REPORT_PROGRESS, SUBMIT_HANDOFF, ASK_CEO, WIKI_READ];
    let mut add = |n: &'static str| {
        if !out.contains(&n) {
            out.push(n);
        }
    };
    for cap in &caps.allowed_tools {
        match cap.as_str() {
            "fs_read" | "read_only_all" | "telemetry_query" => {
                add(FS_READ);
                add(FS_LIST);
            }
            "fs_write" => {
                add(FS_READ);
                add(FS_LIST);
                add(FS_WRITE);
                add(FS_PATCH);
                add(FS_DELETE);
            }
            "fs_rw" => {
                add(FS_READ);
                add(FS_LIST);
                add(FS_WRITE);
                add(FS_PATCH);
                add(FS_DELETE);
            }
            "ast_search" | "ast_symbols" => {
                add(AST_SYMBOLS);
                add(AST_SEARCH);
            }
            "git_diff" | "git" | "git_status" => {
                add(GIT_DIFF);
                add(GIT_STATUS);
            }
            "terminal_test" | "terminal_build" | "terminal" | "sandbox_exec" => add(SANDBOX_EXEC),
            "wiki_write" => add(WIKI_WRITE),
            "code_search" => add(CODE_SEARCH),
            _ => {} // browser_preview, mcp_*: Phase 4
        }
    }
    if has_peers {
        add(CONSULT);
    }
    out
}

/// JSON-schema tool specs for a turn.
pub fn tool_specs(
    caps: &Capabilities,
    has_peers: bool,
    routes: &[HandsOffTo],
    discovery: bool,
    peer_roles: &[String],
) -> Vec<ToolSpec> {
    use names::*;
    let path =
        json!({ "type": "string", "description": "Workspace-relative path, e.g. src/app.ts" });
    let mut conditions: Vec<String> = routes.iter().map(|r| r.condition.clone()).collect();
    conditions.dedup();
    if conditions.is_empty() {
        conditions.push("COMPLETED".into());
    }
    let route_help: Vec<String> = routes
        .iter()
        .map(|r| format!("{} → {}", r.condition, r.target_role))
        .collect();
    let mut handoff_props = json!({
        "route_condition": { "type": "string", "enum": conditions, "description": format!("Where the work goes: {}", if route_help.is_empty() { "COMPLETED → done".to_owned() } else { route_help.join("; ") }) },
        "executive_summary": { "type": "string", "description": "Two or three sentences on what you did." },
        "artifacts_modified": { "type": "array", "items": { "type": "object", "properties": {
            "path": { "type": "string" }, "action": { "type": "string", "enum": ["CREATED", "MODIFIED", "DELETED"] }, "description": { "type": "string" } }, "required": ["path", "action"] } },
        "verification_evidence": { "type": "object", "properties": {
            "commands_executed": { "type": "array", "items": { "type": "string" } }, "exit_code": { "type": "integer" }, "summary": { "type": "string" } } },
        "defect_report": { "type": "object", "description": "Required when sending work back.", "properties": {
            "severity": { "type": "string", "enum": ["LOW", "MEDIUM", "HIGH", "CRITICAL"] },
            "blocking_issues": { "type": "array", "items": { "type": "object", "properties": {
                "file": { "type": "string" }, "line_range": { "type": "string" }, "issue": { "type": "string" }, "expected_fix": { "type": "string" } }, "required": ["file", "issue"] } },
            "reproduction_command": { "type": "string" } }, "required": ["severity", "blocking_issues"] },
        "open_questions_for_next_agent": { "type": "array", "items": { "type": "string" } }
    });
    if discovery {
        handoff_props["plan"] = json!({
            "type": "object",
            "description": "The task plan for the team. Keys are short ids you invent; depends_on refers to keys in this plan.",
            "properties": {
                "stories": { "type": "integer", "description": "Number of user stories." },
                "tasks": { "type": "array", "items": { "type": "object", "properties": {
                    "key": { "type": "string" }, "title": { "type": "string" }, "description": { "type": "string" },
                    "role": { "type": "string", "description": "Role key of who does it, e.g. BACKEND_DEV" },
                    "phase": { "type": "string", "enum": ["BLUEPRINT", "BUILD", "VERIFY", "DELIVER"] },
                    "priority": { "type": "integer", "minimum": 1, "maximum": 3 },
                    "depends_on": { "type": "array", "items": { "type": "string" } },
                    "acceptance_criteria": { "type": "array", "items": { "type": "string" } } },
                    "required": ["key", "title", "role", "phase"] } }
            },
            "required": ["tasks"]
        });
    }
    let mut required = vec!["route_condition", "executive_summary"];
    if discovery {
        required.push("plan");
    }
    let all = vec![
        spec(
            FS_READ,
            "Read a text file (optionally a line range).",
            json!({ "type": "object", "properties": {
            "path": path, "start_line": { "type": "integer" }, "max_lines": { "type": "integer" } }, "required": ["path"] }),
        ),
        spec(
            FS_WRITE,
            "Create or overwrite a file with the full content.",
            json!({ "type": "object", "properties": {
            "path": path, "content": { "type": "string" } }, "required": ["path", "content"] }),
        ),
        spec(
            FS_PATCH,
            "Apply a unified diff (`@@ -a,b +c,d @@` hunks with context lines) to one file.",
            json!({ "type": "object", "properties": {
            "path": path, "diff": { "type": "string" } }, "required": ["path", "diff"] }),
        ),
        spec(
            FS_LIST,
            "List a folder (recursively if asked).",
            json!({ "type": "object", "properties": {
            "path": { "type": "string", "description": "Folder; default the workspace root" }, "recursive": { "type": "boolean" } } }),
        ),
        spec(
            FS_DELETE,
            "Delete one file.",
            json!({ "type": "object", "properties": { "path": path }, "required": ["path"] }),
        ),
        spec(
            AST_SYMBOLS,
            "List functions, types, classes, headings … in a source file (tree-sitter).",
            json!({ "type": "object", "properties": { "path": path }, "required": ["path"] }),
        ),
        spec(
            AST_SEARCH,
            "Run a tree-sitter query over files, e.g. `(call_expression) @call`.",
            json!({ "type": "object", "properties": {
            "paths": { "type": "array", "items": { "type": "string" } }, "query": { "type": "string" } }, "required": ["paths", "query"] }),
        ),
        spec(
            GIT_DIFF,
            "Unified diff of the workspace against the integration branch (all changed files, or the given paths).",
            json!({ "type": "object", "properties": {
            "paths": { "type": "array", "items": { "type": "string" } } } }),
        ),
        spec(
            GIT_STATUS,
            "Files changed in the workspace since the integration branch.",
            json!({ "type": "object", "properties": {} }),
        ),
        spec(
            SANDBOX_EXEC,
            "Run a shell command in the sandbox (workspace as working directory, no network, 120 s limit).",
            json!({ "type": "object", "properties": {
            "command": { "type": "string", "description": "e.g. `npm test` or `cargo test --workspace`" } }, "required": ["command"] }),
        ),
        spec(
            WIKI_READ,
            "Read a shared document (records that you read it).",
            json!({ "type": "object", "properties": { "path": path }, "required": ["path"] }),
        ),
        spec(
            WIKI_WRITE,
            "Write a shared document; records a revision and notifies colleagues who share it.",
            json!({ "type": "object", "properties": {
            "path": path, "content": { "type": "string" }, "note": { "type": "string", "description": "What changed, in a few words." } }, "required": ["path", "content"] }),
        ),
        spec(
            CODE_SEARCH,
            "Search the code base for words or identifiers; returns the best matching lines and symbols.",
            json!({ "type": "object", "properties": {
            "query": { "type": "string" }, "max_results": { "type": "integer" } }, "required": ["query"] }),
        ),
        spec(
            CONSULT,
            "Ask a colleague a quick question. You wait for the answer; it does not end your task.",
            json!({ "type": "object", "properties": {
            "target_role": { "type": "string", "enum": peer_roles }, "question": { "type": "string" } }, "required": ["target_role", "question"] }),
        ),
        spec(
            REPORT_PROGRESS,
            "Tell the CEO where you are: the steps of your plan, the current one, and the acceptance criteria status.",
            json!({ "type": "object", "properties": {
            "steps": { "type": "array", "items": { "type": "string" } }, "current": { "type": "integer", "description": "0-based index of the current step" },
            "label": { "type": "string" }, "thought": { "type": "string", "description": "One sentence on what you are thinking now." },
            "criteria": { "type": "array", "items": { "type": "object", "properties": {
                "text": { "type": "string" }, "status": { "type": "string", "enum": ["TODO", "DOING", "DONE"] } }, "required": ["text", "status"] } } },
            "required": ["steps", "current"] }),
        ),
        spec(
            ASK_CEO,
            "Ask the CEO a question when a decision is theirs. You wait for the answer.",
            json!({ "type": "object", "properties": {
            "question": { "type": "string" }, "options": { "type": "array", "items": { "type": "string" } } }, "required": ["question"] }),
        ),
        spec(
            SUBMIT_HANDOFF,
            "Finish your task and hand it to the next step. Call exactly once.",
            json!({ "type": "object", "properties": handoff_props, "required": required }),
        ),
    ];
    let allowed = tool_names(caps, has_peers);
    all.into_iter()
        .filter(|t| allowed.contains(&t.name.as_str()))
        .collect()
}

/// Layer 2: who the agent is, from its current revision.
pub fn layer2(blueprint: &AgentBlueprint) -> String {
    format!(
        "# You\n\nYou are {}, {} (role key: {}).\n\n{}",
        blueprint.name,
        blueprint.title,
        blueprint.role_key,
        blueprint.user_authored_prompt.render()
    )
}

/// Layer 3: the live roster, regenerated from the current team (prompts doc §4, "Why layer 3").
pub fn layer3(
    me: &AgentBlueprint,
    team: &[(Agent, AgentBlueprint)],
    previous_sender: Option<&Agent>,
) -> String {
    let names_for = |role: &str| -> Vec<String> {
        team.iter()
            .filter(|(a, _)| a.role == role && a.dismissed_at.is_none())
            .map(|(a, _)| format!("{} ({})", a.name, a.title))
            .collect()
    };
    let mut out = String::from("# Your colleagues right now\n");
    let topo = &me.collaboration_topology;
    if let Some(sender) = previous_sender {
        out.push_str(&format!(
            "\nThis task came to you from {} ({}). `$PREVIOUS_SENDER` means them.\n",
            sender.name, sender.role
        ));
    }
    if !topo.receives_from.is_empty() {
        out.push_str("\nYou receive work from:\n");
        for r in &topo.receives_from {
            let who = names_for(&r.source_role);
            out.push_str(&format!(
                "- {}{} ({})\n",
                r.source_role,
                if who.is_empty() {
                    String::new()
                } else {
                    format!(": {}", who.join(", "))
                },
                r.trigger
            ));
        }
    }
    if !topo.collaborates_with.is_empty() {
        out.push_str("\nYou may consult (`consult_colleague`):\n");
        for c in &topo.collaborates_with {
            let who = names_for(&c.target_role);
            out.push_str(&format!(
                "- {}: {} · {}{}\n",
                c.target_role,
                if who.is_empty() {
                    "nobody holds this role yet".to_owned()
                } else {
                    who.join(", ")
                },
                c.interaction_mode,
                if c.shared_files.is_empty() {
                    String::new()
                } else {
                    format!(" · shared files: {}", c.shared_files.join(", "))
                }
            ));
        }
    }
    out.push_str("\nWhen you finish, `submit_handoff` routes your work:\n");
    if topo.hands_off_to.is_empty() {
        out.push_str("- COMPLETED → the task is done.\n");
    }
    for r in &topo.hands_off_to {
        let target = if r.target_role == PREVIOUS_SENDER {
            match previous_sender {
                Some(s) => format!("back to {} ({})", s.name, s.role),
                None => "back to whoever sent you the work".to_owned(),
            }
        } else if r.target_role.eq_ignore_ascii_case(ROUTE_DONE) {
            "done".to_owned()
        } else if is_ceo_target(&r.target_role) {
            "the CEO for approval".to_owned()
        } else {
            let who = names_for(&r.target_role);
            if who.is_empty() {
                format!(
                    "{} (nobody holds this role yet; the work waits in their queue)",
                    r.target_role
                )
            } else {
                format!("{} ({})", r.target_role, who.join(", "))
            }
        };
        out.push_str(&format!(
            "- {} → {}{} · sent as {}\n",
            r.condition,
            target,
            if r.require_human_gate {
                " · the CEO approves first"
            } else {
                ""
            },
            r.handoff_type
        ));
    }
    let mut roles: Vec<String> = team
        .iter()
        .filter(|(a, _)| a.dismissed_at.is_none())
        .map(|(a, _)| format!("{} ({}, {})", a.name, a.role, a.title))
        .collect();
    roles.sort();
    out.push_str(&format!("\nEveryone on the floor: {}.\n", roles.join("; ")));
    out
}

/// Layer 4: pinned documents, trimmed.
pub fn layer4(docs: &[(String, String)]) -> String {
    if docs.is_empty() {
        return "# Shared documents\n\nNo documents are pinned yet.".to_owned();
    }
    let mut out = String::from("# Shared documents (pinned for everyone)\n");
    let mut used = 0;
    for (path, content) in docs {
        if used >= DOCS_TOTAL {
            out.push_str(&format!("\n## {path}\n(omitted; read it with wiki_read)\n"));
            continue;
        }
        let mut body: String = content.chars().take(DOC_LIMIT).collect();
        if body.len() < content.len() {
            body.push_str("\n…(truncated; read the whole file with wiki_read)");
        }
        used += body.len();
        out.push_str(&format!("\n## {path}\n\n{body}\n"));
    }
    out
}

/// Layer 5: the task message.
pub fn layer5(
    project: &Project,
    task: &Task,
    depends_on: &[&Task],
    inbox: &[Handoff],
    directives: &[String],
    notices: &[String],
    reviewing: bool,
) -> String {
    let mut out = format!(
        "# Task {} · {}\n\nProject: {}\nPhase: {}\nPriority: {}\n",
        task.key, task.title, project.name, task.phase, task.priority
    );
    if reviewing {
        out.push_str("\nYou are reviewing this task, which a colleague submitted.\n");
    }
    if task.rework_count > 0 {
        out.push_str(&format!(
            "\nThis is rework round {} (the limit stops automatic routing).\n",
            task.rework_count
        ));
    }
    if !task.description.trim().is_empty() {
        out.push_str(&format!("\n## What to do\n\n{}\n", task.description.trim()));
    }
    if !task.acceptance_criteria.is_empty() {
        out.push_str("\n## Acceptance criteria\n\n");
        for c in &task.acceptance_criteria {
            out.push_str(&format!(
                "- [{}] {}\n",
                if c.status == CriterionStatus::Done {
                    "x"
                } else {
                    " "
                },
                c.text
            ));
        }
    }
    if !project.brief.trim().is_empty() {
        out.push_str(&format!(
            "\n## The CEO's brief\n\n{}\n",
            project.brief.trim()
        ));
    }
    if !depends_on.is_empty() {
        out.push_str("\n## Finished before this task\n\n");
        for t in depends_on {
            out.push_str(&format!("- {} {} ({})\n", t.key, t.title, t.status));
        }
    }
    for h in inbox {
        out.push_str(&format!(
            "\n## Handoff from {} · {} ({})\n\n{}\n",
            h.from_agent_id.as_deref().unwrap_or("the CEO"),
            h.handoff_type,
            h.route_condition,
            h.packet.executive_summary
        ));
        if !h.packet.artifacts_modified.is_empty() {
            out.push_str("\nFiles:\n");
            for a in &h.packet.artifacts_modified {
                out.push_str(&format!("- {} {} {}\n", a.action, a.path, a.description));
            }
        }
        if let Some(ev) = &h.packet.verification_evidence {
            out.push_str(&format!(
                "\nVerification: {} (exit {}) {}\n",
                ev.commands_executed.join("; "),
                ev.exit_code.map_or("?".to_owned(), |c| c.to_string()),
                ev.summary
            ));
        }
        if let Some(defect) = &h.packet.defect_report {
            out.push_str(&format!("\nDefect report ({}):\n", defect.severity));
            for issue in &defect.blocking_issues {
                out.push_str(&format!(
                    "- {}{}: {}{}\n",
                    issue.file,
                    issue
                        .line_range
                        .as_deref()
                        .map(|l| format!(" lines {l}"))
                        .unwrap_or_default(),
                    issue.issue,
                    issue
                        .expected_fix
                        .as_deref()
                        .map(|f| format!(" Expected fix: {f}"))
                        .unwrap_or_default()
                ));
            }
            if let Some(cmd) = &defect.reproduction_command {
                out.push_str(&format!("Reproduce with: `{cmd}`\n"));
            }
        }
        if !h.packet.open_questions_for_next_agent.is_empty() {
            out.push_str("\nOpen questions:\n");
            for q in &h.packet.open_questions_for_next_agent {
                out.push_str(&format!("- {q}\n"));
            }
        }
    }
    if !directives.is_empty() {
        out.push_str(
            "\n## Directives from the CEO for this task (they override everything above)\n\n",
        );
        for d in directives {
            out.push_str(&format!("- {d}\n"));
        }
    }
    if !notices.is_empty() {
        out.push_str("\n## Updates since you last looked\n\n");
        for n in notices {
            out.push_str(&format!("- {n}\n"));
        }
    }
    out.push_str("\nStart with `report_progress`, do the work with your tools, and finish with `submit_handoff`.");
    out
}

/// Replaces handoff sender ids with "Name (ROLE)" for the task message. Senders who left the
/// office keep a readable fallback.
pub fn name_senders(inbox: &mut [Handoff], agents: &[Agent]) {
    for h in inbox {
        if let Some(id) = &h.from_agent_id {
            let label = agents
                .iter()
                .find(|a| &a.id == id)
                .map(|a| format!("{} ({})", a.name, a.role))
                .unwrap_or_else(|| "a former colleague".to_owned());
            h.from_agent_id = Some(label);
        }
    }
}

/// A defect report as text for a rework notice.
pub fn render_defect(packet: &HandoffPacket) -> String {
    let mut out = packet.executive_summary.clone();
    if let Some(defect) = &packet.defect_report {
        out.push_str(&format!("\nSeverity {}.", defect.severity));
        for issue in &defect.blocking_issues {
            out.push_str(&format!(
                "\n- {}{}: {}{}",
                issue.file,
                issue
                    .line_range
                    .as_deref()
                    .map(|l| format!(" lines {l}"))
                    .unwrap_or_default(),
                issue.issue,
                issue
                    .expected_fix
                    .as_deref()
                    .map(|f| format!(" Expected fix: {f}"))
                    .unwrap_or_default()
            ));
        }
        if let Some(cmd) = &defect.reproduction_command {
            out.push_str(&format!("\nReproduce with `{cmd}`."));
        }
    }
    out
}

/// The system blocks with cache breakpoints after layers 1, 2 and 4.
pub fn system_blocks(l1: &str, l2: &str, l3: &str, l4: &str) -> Vec<SystemBlock> {
    vec![
        SystemBlock {
            text: l1.to_owned(),
            cache: true,
        },
        SystemBlock {
            text: l2.to_owned(),
            cache: true,
        },
        SystemBlock {
            text: l3.to_owned(),
            cache: false,
        },
        SystemBlock {
            text: l4.to_owned(),
            cache: true,
        },
    ]
}

/// The layers as clients see them (`GetCompiledPrompt`).
pub fn compiled(
    agent: &Agent,
    l1: &str,
    l2: &str,
    l3: &str,
    l4: &str,
    l5: &str,
    tools: &[ToolSpec],
) -> CompiledPrompt {
    let layers = vec![
        PromptLayer {
            layer: 1,
            name: "Protocol envelope".into(),
            cached: true,
            text: l1.to_owned(),
        },
        PromptLayer {
            layer: 2,
            name: "Your prompt".into(),
            cached: true,
            text: l2.to_owned(),
        },
        PromptLayer {
            layer: 3,
            name: "Colleagues".into(),
            cached: false,
            text: l3.to_owned(),
        },
        PromptLayer {
            layer: 4,
            name: "Shared documents".into(),
            cached: true,
            text: l4.to_owned(),
        },
        PromptLayer {
            layer: 5,
            name: "Task".into(),
            cached: false,
            text: l5.to_owned(),
        },
    ];
    let chars: usize = layers.iter().map(|l| l.text.len()).sum::<usize>()
        + tools
            .iter()
            .map(|t| t.parameters.to_string().len() + t.description.len())
            .sum::<usize>();
    CompiledPrompt {
        agent_id: agent.id.clone(),
        rev: agent.current_rev,
        layers,
        tools: tools.iter().map(|t| t.name.clone()).collect(),
        approx_tokens: (chars / 4) as u32,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use office_protocol::samples;

    #[test]
    fn capabilities_map_to_tools() {
        let caps = Capabilities {
            allowed_tools: vec![
                "fs_rw".into(),
                "terminal_test".into(),
                "git_diff".into(),
                "browser_preview".into(),
            ],
            ..Capabilities::default()
        };
        let names = tool_names(&caps, true);
        for n in [
            "fs_read",
            "fs_write",
            "fs_patch",
            "sandbox_exec",
            "git_diff",
            "consult_colleague",
            "submit_handoff",
            "report_progress",
        ] {
            assert!(names.contains(&n), "{n} in {names:?}");
        }
        assert!(!names.contains(&"wiki_write"));
        let ro = Capabilities {
            allowed_tools: vec!["fs_read".into()],
            ..Capabilities::default()
        };
        assert!(!tool_names(&ro, false).contains(&"fs_write"));
        let bp = samples::blueprint();
        let specs = tool_specs(
            &caps,
            true,
            &bp.collaboration_topology.hands_off_to,
            false,
            &["ARCHITECT".into()],
        );
        let handoff = specs.iter().find(|s| s.name == "submit_handoff").unwrap();
        assert_eq!(
            handoff.parameters["properties"]["route_condition"]["enum"],
            json!(["COMPLETED"])
        );
        assert!(handoff.parameters["properties"].get("plan").is_none());
        let with_plan = tool_specs(&caps, true, &[], true, &[]);
        let handoff = with_plan
            .iter()
            .find(|s| s.name == "submit_handoff")
            .unwrap();
        assert!(handoff.parameters["properties"].get("plan").is_some());
    }

    #[test]
    fn roster_names_current_colleagues_and_routes() {
        let me = samples::blueprint();
        let mut arch = samples::agent();
        arch.id = "omar".into();
        arch.name = "Omar".into();
        arch.role = "ARCHITECT".into();
        arch.title = "System Architect".into();
        let team = vec![(arch.clone(), samples::blueprint())];
        let text = layer3(&me, &team, Some(&arch));
        assert!(text.contains("came to you from Omar (ARCHITECT)"), "{text}");
        assert!(
            text.contains("ARCHITECT: Omar (System Architect)"),
            "{text}"
        );
        assert!(
            text.contains("COMPLETED → QA_TESTER (nobody holds this role yet"),
            "{text}"
        );
    }

    #[test]
    fn task_message_carries_defects_and_directives() {
        let project = samples::project();
        let task = samples::task();
        let handoff = samples::handoff();
        let text = layer5(
            &project,
            &task,
            &[],
            &[handoff],
            &["Use Zustand.".into()],
            &["docs/API_CONTRACTS.md changed".into()],
            false,
        );
        assert!(text.starts_with("# Task TSK-111 · Task board UI with drag and drop"));
        assert!(text.contains("Defect report (HIGH)"));
        assert!(text.contains("Reproduce with: `npm test -- auth.refresh.race`"));
        assert!(text.contains("Directives from the CEO"));
        assert!(text.contains("- [x] Columns render"));
    }
}
