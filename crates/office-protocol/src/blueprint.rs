//! `AgentBlueprint`: the user-owned definition of an employee (`agent_prompts_and_sop.md` §2).
//!
//! Every revision of an agent is an immutable blueprint snapshot (`agent_prompt_revisions`).
//! Nothing about a role is hard-coded in the daemon: starter roles are blueprint templates.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Target role meaning "the agent who sent me this task" (`$PREVIOUS_SENDER`).
pub const PREVIOUS_SENDER: &str = "$PREVIOUS_SENDER";
/// Route target that completes the task.
pub const ROUTE_DONE: &str = "DONE";
/// Route targets that escalate to the CEO (you).
pub const ROUTE_CEO: &[&str] = &["USER", "CEO", "HUMAN_APPROVAL", "USER_HUD_ALERTS"];
/// Role key of the Scrum Master, the one fixed seat.
pub const SCRUM_MASTER: &str = "SCRUM_MASTER";
/// Role key used for gate nodes.
pub const CEO_ROLE: &str = "CEO";
/// Navy, reserved for the Scrum Master (DS-Color avatar tints).
pub const SCRUM_MASTER_TINT: &str = "#26304D";

/// Complete agent configuration (one revision).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AgentBlueprint {
    /// Display name, e.g. "Sara".
    pub name: String,
    /// Free-form upper-case role key, unique per project (ADR-0006).
    pub role_key: String,
    /// Job title, e.g. "Security & Auth Lead".
    pub title: String,
    /// Group label, e.g. "Engineering / Security".
    #[serde(default)]
    pub category_tag: Option<String>,
    pub avatar_config: AvatarConfig,
    pub llm_config: LlmConfig,
    pub user_authored_prompt: UserAuthoredPrompt,
    pub collaboration_topology: CollaborationTopology,
    pub capabilities_and_sandbox: Capabilities,
}

/// Appearance and seat.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AvatarConfig {
    /// Appearance catalogue id (`avatar_sprite`).
    pub sprite_id: String,
    /// Identity tint (one of the eight DS tints; navy is the Scrum Master's).
    pub badge_color: String,
    /// Preferred desk slot id (`A1` … `B4`, `E1` …); the daemon picks one when absent.
    #[serde(default)]
    pub desk_slot: Option<String>,
    /// Appearance details used by the floor (shirt, skin, hair, style).
    #[serde(default)]
    pub look: Option<AvatarLook>,
}

/// Person drawing parameters from Office-Iso.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AvatarLook {
    pub shirt: String,
    pub skin: String,
    pub hair: String,
    /// `long`, `short` or `bun`.
    pub style: String,
}

/// Model routing for one agent (`technical_prd.md` §4.3).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct LlmConfig {
    /// Model id, e.g. `anthropic/claude-sonnet-5`.
    pub primary_model: String,
    #[serde(default)]
    pub fallback_model: Option<String>,
    #[serde(default = "default_temperature")]
    pub temperature: f64,
    #[serde(default = "default_max_tokens")]
    pub max_tokens_per_turn: u32,
    /// Per-task spend cap: the task pauses and asks when it is reached.
    #[serde(default)]
    pub task_spend_cap_usd: Option<f64>,
    /// Use provider prompt caching (Anthropic `cache_control`).
    #[serde(default = "default_true")]
    pub cache_prompts: bool,
}

fn default_temperature() -> f64 {
    0.2
}

fn default_max_tokens() -> u32 {
    8192
}

fn default_true() -> bool {
    true
}

/// The three free-text sections the user writes (prompt layer 2).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct UserAuthoredPrompt {
    pub mission_and_persona: String,
    pub step_by_step_duties: String,
    pub constraints_and_rules: String,
}

impl UserAuthoredPrompt {
    /// Layer 2 as one text block (also stored in `agents.system_prompt`).
    pub fn render(&self) -> String {
        let mut out = String::new();
        for (title, body) in [
            ("Mission and persona", &self.mission_and_persona),
            ("Step-by-step duties", &self.step_by_step_duties),
            ("Constraints and rules", &self.constraints_and_rules),
        ] {
            if body.trim().is_empty() {
                continue;
            }
            if !out.is_empty() {
                out.push_str("\n\n");
            }
            out.push_str("## ");
            out.push_str(title);
            out.push_str("\n\n");
            out.push_str(body.trim_end());
        }
        out
    }
}

/// Who sends work to this agent, who it consults and where finished work goes.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct CollaborationTopology {
    #[serde(default)]
    pub receives_from: Vec<ReceivesFrom>,
    #[serde(default)]
    pub collaborates_with: Vec<CollaboratesWith>,
    #[serde(default)]
    pub hands_off_to: Vec<HandsOffTo>,
}

/// An upstream edge: a role (or `USER_PROMPT`, `USER_DIRECT`) and its trigger.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ReceivesFrom {
    pub source_role: String,
    pub trigger: String,
}

/// A peer this agent may consult or co-work with.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct CollaboratesWith {
    pub target_role: String,
    /// `ASK_AND_ADVISE`, `READ_ONLY_CONSULT` or `CO_WORK_SYNC`.
    pub interaction_mode: String,
    /// Globs of files shared with this peer (co-working notices).
    #[serde(default)]
    pub shared_files: Vec<String>,
}

/// A downstream routing rule (`hands_off_to`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct HandsOffTo {
    /// Route condition the agent's handoff must name, e.g. `COMPLETED`, `APPROVED`, `REJECTED`.
    pub condition: String,
    /// Role key, `$PREVIOUS_SENDER`, `DONE` or a CEO target.
    pub target_role: String,
    /// Open handoff type, e.g. `CODE_SUBMIT`, `QA_REJECT` (ADR-0005).
    pub handoff_type: String,
    /// Ask the CEO before the handoff lands (a route gate).
    #[serde(default)]
    pub require_human_gate: bool,
}

/// Tool and path permissions (`capabilities_and_sandbox`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Capabilities {
    /// Capability names: `fs_read`, `fs_write`, `fs_rw`, `ast_search`, `git_diff`,
    /// `terminal_test`, `terminal_build`, `wiki_write`, `code_search`, `mcp_*`, …
    #[serde(default)]
    pub allowed_tools: Vec<String>,
    /// Globs the agent may write (and read).
    #[serde(default)]
    pub writable_paths: Vec<String>,
    /// Globs the agent may only read.
    #[serde(default)]
    pub read_only_paths: Vec<String>,
    #[serde(default)]
    pub can_spawn_subtasks: bool,
    #[serde(default = "default_true")]
    pub auto_accept_from_queue: bool,
    /// May run gated package installs with network (Tier 2 egress allowlist).
    #[serde(default)]
    pub allow_package_network: bool,
}

impl Default for Capabilities {
    fn default() -> Self {
        Self {
            allowed_tools: Vec::new(),
            writable_paths: Vec::new(),
            read_only_paths: vec!["**".to_owned()],
            can_spawn_subtasks: false,
            auto_accept_from_queue: true,
            allow_package_network: false,
        }
    }
}

/// A role template file (`~/.virtual-office/templates/<ROLE>.json`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct RoleTemplate {
    /// Template key, equal to the default role key.
    pub key: String,
    /// One line for the template chips in the hire wizard.
    pub summary: String,
    pub blueprint: AgentBlueprint,
}

/// A portable team (`.office-team.json`, `agent_prompts_and_sop.md` §7.3).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TeamPreset {
    /// Always `office-team`.
    pub format: String,
    pub version: u32,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub members: Vec<AgentBlueprint>,
}

impl TeamPreset {
    pub const FORMAT: &'static str = "office-team";
}

/// Is `target` a CEO escalation target?
pub fn is_ceo_target(target: &str) -> bool {
    ROUTE_CEO.iter().any(|t| t.eq_ignore_ascii_case(target))
}

/// Checks a role key: upper case, digits and `_`, starting with a letter (schema `CHECK`).
pub fn valid_role_key(key: &str) -> bool {
    let mut chars = key.chars();
    matches!(chars.next(), Some('A'..='Z'))
        && chars.all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
        && key.len() <= 40
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn role_keys() {
        assert!(valid_role_key("SECURITY_AUDITOR"));
        assert!(valid_role_key("QA2"));
        assert!(!valid_role_key("qa"));
        assert!(!valid_role_key("_QA"));
        assert!(!valid_role_key("QA-1"));
        assert!(is_ceo_target("human_approval"));
        assert!(!is_ceo_target("QA_TESTER"));
    }

    #[test]
    fn prompt_render_skips_empty_sections() {
        let p = UserAuthoredPrompt {
            mission_and_persona: "You test.".into(),
            step_by_step_duties: String::new(),
            constraints_and_rules: "Never skip tests.".into(),
        };
        let text = p.render();
        assert!(text.starts_with("## Mission and persona\n\nYou test."));
        assert!(!text.contains("Step-by-step"));
        assert!(text.ends_with("Never skip tests."));
    }
}
