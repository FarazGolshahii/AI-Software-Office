//! Starter role templates and team presets (prompts doc §6, §7.3; plan P1.7).
//!
//! Nothing about a role is hard-coded in the engine: the templates are editable JSON. The
//! seeds below are written to `~/.virtual-office/templates/` on first start; from then on the
//! engine reads that folder, so your edits win.

use std::path::{Path, PathBuf};

use office_protocol::{AgentBlueprint, ErrorInfo, RoleTemplate, TeamPreset};

/// The seeds compiled into the daemon (written once, then read from disk).
pub const ROLE_SEEDS: &[(&str, &str)] = &[
    (
        "PM_ANALYST",
        include_str!("../templates/roles/PM_ANALYST.json"),
    ),
    (
        "ARCHITECT",
        include_str!("../templates/roles/ARCHITECT.json"),
    ),
    (
        "UI_DESIGNER",
        include_str!("../templates/roles/UI_DESIGNER.json"),
    ),
    (
        "FRONTEND_DEV",
        include_str!("../templates/roles/FRONTEND_DEV.json"),
    ),
    (
        "BACKEND_DEV",
        include_str!("../templates/roles/BACKEND_DEV.json"),
    ),
    (
        "QA_TESTER",
        include_str!("../templates/roles/QA_TESTER.json"),
    ),
    (
        "SCRUM_MASTER",
        include_str!("../templates/roles/SCRUM_MASTER.json"),
    ),
    (
        "SECURITY_AUDITOR",
        include_str!("../templates/roles/SECURITY_AUDITOR.json"),
    ),
    (
        "TECH_WRITER",
        include_str!("../templates/roles/TECH_WRITER.json"),
    ),
    ("DEVOPS", include_str!("../templates/roles/DEVOPS.json")),
    (
        "PERF_OPTIMIZER",
        include_str!("../templates/roles/PERF_OPTIMIZER.json"),
    ),
];

const THREE_AGENT: &str = include_str!("../templates/teams/three-agent.office-team.json");

/// Built-in team presets (Onboarding step 3): key, name, role keys.
pub const TEAM_SEEDS: &[(&str, &str, &[&str])] = &[
    (
        "full-stack",
        "Full-stack",
        &[
            "PM_ANALYST",
            "ARCHITECT",
            "UI_DESIGNER",
            "FRONTEND_DEV",
            "BACKEND_DEV",
            "QA_TESTER",
            "SCRUM_MASTER",
        ],
    ),
    (
        "core-five",
        "Core five",
        &[
            "PM_ANALYST",
            "ARCHITECT",
            "FRONTEND_DEV",
            "BACKEND_DEV",
            "QA_TESTER",
            "SCRUM_MASTER",
        ],
    ),
    ("scrum-only", "Just the Scrum Master", &["SCRUM_MASTER"]),
];

/// Template storage under the office home.
#[derive(Debug, Clone)]
pub struct Templates {
    dir: PathBuf,
}

impl Templates {
    pub fn new(home: &Path) -> Self {
        Self {
            dir: home.join("templates"),
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Writes missing seeds; never overwrites your edits.
    pub fn install(&self) -> std::io::Result<()> {
        let roles = self.dir.join("roles");
        let teams = self.dir.join("teams");
        std::fs::create_dir_all(&roles)?;
        std::fs::create_dir_all(&teams)?;
        for (key, json) in ROLE_SEEDS {
            let path = roles.join(format!("{key}.json"));
            if !path.exists() {
                std::fs::write(path, json)?;
            }
        }
        for (key, _, _) in TEAM_SEEDS {
            let path = teams.join(format!("{key}.office-team.json"));
            if !path.exists()
                && let Ok(preset) = self.builtin_team(key)
            {
                std::fs::write(
                    path,
                    serde_json::to_string_pretty(&preset).unwrap_or_default(),
                )?;
            }
        }
        let three = teams.join("three-agent.office-team.json");
        if !three.exists() {
            std::fs::write(three, THREE_AGENT)?;
        }
        Ok(())
    }

    /// A role template: the file on disk, else the seed.
    pub fn role(&self, key: &str) -> Result<RoleTemplate, ErrorInfo> {
        let path = self.dir.join("roles").join(format!("{key}.json"));
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(_) => ROLE_SEEDS
                .iter()
                .find(|(k, _)| *k == key)
                .map(|(_, j)| (*j).to_owned())
                .ok_or_else(|| ErrorInfo::not_found(format!("role template {key}")))?,
        };
        serde_json::from_str(&text)
            .map_err(|e| ErrorInfo::invalid(format!("role template {key} is not valid: {e}")))
    }

    /// Every role template available (disk first, then seeds not on disk).
    pub fn roles(&self) -> Vec<RoleTemplate> {
        let mut out: Vec<RoleTemplate> = Vec::new();
        if let Ok(entries) = std::fs::read_dir(self.dir.join("roles")) {
            for e in entries.flatten() {
                if let Ok(text) = std::fs::read_to_string(e.path())
                    && let Ok(t) = serde_json::from_str::<RoleTemplate>(&text)
                {
                    out.push(t);
                }
            }
        }
        for (key, json) in ROLE_SEEDS {
            if !out.iter().any(|t| t.key == *key)
                && let Ok(t) = serde_json::from_str::<RoleTemplate>(json)
            {
                out.push(t);
            }
        }
        out.sort_by(|a, b| a.key.cmp(&b.key));
        out
    }

    fn builtin_team(&self, key: &str) -> Result<TeamPreset, ErrorInfo> {
        if key == "three-agent" {
            return parse_team(THREE_AGENT);
        }
        let (_, name, roles) = TEAM_SEEDS
            .iter()
            .find(|(k, _, _)| *k == key)
            .ok_or_else(|| ErrorInfo::not_found(format!("team preset {key}")))?;
        let members = roles
            .iter()
            .map(|r| self.role(r).map(|t| t.blueprint))
            .collect::<Result<Vec<AgentBlueprint>, _>>()?;
        Ok(TeamPreset {
            format: TeamPreset::FORMAT.to_owned(),
            version: 1,
            name: (*name).to_owned(),
            description: format!("{} seats", members.len()),
            members,
        })
    }

    /// A team by key (`full-stack`, `core-five`, `scrum-only`, `three-agent`) or file path.
    pub fn team(&self, key_or_path: &str) -> Result<TeamPreset, ErrorInfo> {
        let on_disk = self
            .dir
            .join("teams")
            .join(format!("{key_or_path}.office-team.json"));
        if let Ok(text) = std::fs::read_to_string(&on_disk) {
            return parse_team(&text);
        }
        if let Ok(preset) = self.builtin_team(key_or_path) {
            return Ok(preset);
        }
        let path = Path::new(key_or_path);
        let text = std::fs::read_to_string(path)
            .map_err(|_| ErrorInfo::not_found(format!("team preset {key_or_path}")))?;
        parse_team(&text)
    }
}

/// Parses and checks a `.office-team.json`.
pub fn parse_team(text: &str) -> Result<TeamPreset, ErrorInfo> {
    let preset: TeamPreset = serde_json::from_str(text)
        .map_err(|e| ErrorInfo::invalid(format!("not a team preset: {e}")))?;
    if preset.format != TeamPreset::FORMAT {
        return Err(ErrorInfo::invalid(format!(
            "unknown preset format `{}` (expected `office-team`)",
            preset.format
        )));
    }
    if preset.members.is_empty() {
        return Err(ErrorInfo::invalid("the preset has no members"));
    }
    Ok(preset)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeds_parse_and_install_without_overwriting() {
        for (key, json) in ROLE_SEEDS {
            let t: RoleTemplate =
                serde_json::from_str(json).unwrap_or_else(|e| panic!("{key}: {e}"));
            assert_eq!(t.key, *key);
            assert_eq!(t.blueprint.role_key, *key);
            assert!(office_protocol::valid_role_key(key));
        }
        let dir = tempfile::tempdir().unwrap();
        let templates = Templates::new(dir.path());
        templates.install().unwrap();
        let path = dir.path().join("templates/roles/QA_TESTER.json");
        let mut edited: RoleTemplate =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        edited.blueprint.name = "Mira".into();
        std::fs::write(&path, serde_json::to_string(&edited).unwrap()).unwrap();
        templates.install().unwrap();
        assert_eq!(
            templates.role("QA_TESTER").unwrap().blueprint.name,
            "Mira",
            "edits win"
        );
        assert_eq!(templates.roles().len(), ROLE_SEEDS.len());
        let full = templates.team("full-stack").unwrap();
        assert_eq!(full.members.len(), 7);
        assert_eq!(templates.team("scrum-only").unwrap().members.len(), 1);
        let three = templates.team("three-agent").unwrap();
        assert_eq!(three.members.len(), 4);
        assert!(
            parse_team("{\"format\":\"x\",\"version\":1,\"name\":\"n\",\"members\":[]}").is_err()
        );
    }
}
