use std::collections::BTreeMap;
use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};
use vmux_feature::settings::{SettingsSection, SettingsSectionPlugin};
use vmux_session::RunPlacementOverride;

pub struct AgentSettingsPlugin;

impl Plugin for AgentSettingsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(SettingsSectionPlugin::<AgentSettings>::default())
            .init_resource::<RunPlacementOverride>()
            .add_systems(Update, sync_run_placement_override);
    }
}

fn sync_run_placement_override(
    settings: Option<Res<AgentSettings>>,
    mut policy: ResMut<RunPlacementOverride>,
) {
    let Some(settings) = settings else {
        return;
    };
    if (settings.is_changed() || settings.is_added())
        && policy.0 != settings.allow_run_placement_override
    {
        policy.0 = settings.allow_run_placement_override;
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, Resource)]
#[serde(default)]
pub struct AgentSettings {
    pub allow_run_placement_override: bool,
    pub follow_files: bool,
    pub tidy_files: bool,
    pub tidy_files_max: usize,
    pub tidy_files_auto: bool,
    pub acp: Vec<AcpAgentConfig>,
    pub effort: BTreeMap<String, String>,
}

impl Default for AgentSettings {
    fn default() -> Self {
        Self {
            allow_run_placement_override: false,
            follow_files: true,
            tidy_files: true,
            tidy_files_max: 5,
            tidy_files_auto: false,
            acp: vec![
                AcpAgentConfig {
                    id: "claude".to_string(),
                    name: "Claude Code".to_string(),
                    command: "npx".to_string(),
                    args: vec![
                        "-y".to_string(),
                        "@zed-industries/claude-code-acp@latest".to_string(),
                    ],
                    env: vec![],
                    cwd: None,
                    version: None,
                },
                AcpAgentConfig {
                    id: "codex".to_string(),
                    name: "Codex".to_string(),
                    command: "npx".to_string(),
                    args: vec![
                        "-y".to_string(),
                        "@agentclientprotocol/codex-acp@latest".to_string(),
                    ],
                    env: vec![],
                    cwd: None,
                    version: None,
                },
                AcpAgentConfig {
                    id: "gemini".to_string(),
                    name: "Gemini CLI".to_string(),
                    command: "npx".to_string(),
                    args: vec![
                        "-y".to_string(),
                        "--".to_string(),
                        "@google/gemini-cli@latest".to_string(),
                        "--experimental-acp".to_string(),
                    ],
                    env: vec![],
                    cwd: None,
                    version: None,
                },
            ],
            effort: BTreeMap::new(),
        }
    }
}

impl SettingsSection for AgentSettings {
    const KEY: Option<&'static str> = Some("agent");

    fn normalize(&mut self) {
        for config in &mut self.acp {
            config.normalize();
        }
    }

    fn is_restricted_agent_path(path: &str) -> bool {
        path == "agent"
            || path.starts_with("agent.acp")
            || path.starts_with("agent.allow_run_placement_override")
    }

    fn restricted_agent_update(&self, after: &Self) -> bool {
        self.allow_run_placement_override != after.allow_run_placement_override
            || self.acp != after.acp
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct AcpAgentConfig {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: Vec<(String, String)>,
    #[serde(default)]
    pub cwd: Option<PathBuf>,
    #[serde(default)]
    pub version: Option<String>,
}

impl AcpAgentConfig {
    pub(crate) fn normalize(&mut self) {
        for arg in &mut self.args {
            if arg == "@zed-industries/codex-acp@latest" {
                *arg = "@agentclientprotocol/codex-acp@latest".to_string();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vmux_feature::settings::RawRonFields;

    #[test]
    fn deprecated_codex_package_is_migrated_while_custom_packages_stay_intact() {
        let raw = r#"(
            agent: (
                acp: [
                    (
                        id: "codex",
                        name: "Codex",
                        command: "npx",
                        args: ["-y", "@zed-industries/codex-acp@latest"],
                    ),
                    (
                        id: "custom",
                        name: "Custom",
                        command: "npx",
                        args: ["-y", "@my-org/custom-acp@1.0.0"],
                    ),
                ],
                allow_run_placement_override: true,
                tidy_files_auto: true,
            ),
        )"#;
        let fields = RawRonFields::try_from(raw).unwrap();
        let mut settings = AgentSettings::default();
        settings.apply_ron(&fields.0).unwrap();
        assert_eq!(
            settings.acp[0].args,
            vec!["-y", "@agentclientprotocol/codex-acp@latest"]
        );
        assert_eq!(settings.acp[1].args, vec!["-y", "@my-org/custom-acp@1.0.0"]);
        assert!(settings.allow_run_placement_override);
        assert!(settings.tidy_files_auto);
    }

    #[test]
    fn version_only_acp_entry_parses_with_defaults() {
        let raw = r#"(
            agent: (
                acp: [
                    (
                        id: "vibe",
                        name: "Mistral Vibe",
                        version: Some("1.2.3"),
                    ),
                ],
            ),
        )"#;
        let settings = AgentSettings::from_ron(raw);
        assert_eq!(settings.acp.len(), 1);
        assert_eq!(settings.acp[0].command, "");
        assert_eq!(settings.acp[0].version.as_deref(), Some("1.2.3"));
    }
}
