use std::env;
use std::path::{Path, PathBuf};

use bevy_ecs::prelude::*;
use vmux_agent::{AcpAgentConfig, AgentSettings};
use vmux_manifest::settings::SettingsSection;
use vmux_path::{BoundedRegular, BoundedSymlink, Executable, LinkMetadata};

use super::contract::{
    ConfigOption, PendingApproval, RecentSessionEntry, RunStatusKind, StartInitRequest, StartPhase,
    TranscriptEntry, TranscriptKind,
};

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct ConfiguredAgent {
    pub id: String,
    pub name: String,
    pub command: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub installed: bool,
}

#[derive(Component, Clone, Debug)]
pub(crate) struct StartSession {
    pub workspace: String,
    pub git_branch: Option<String>,
    pub agents: Vec<ConfiguredAgent>,
    pub selected_agent_id: String,
    pub requested_model: Option<String>,
    pub requested_mode: Option<String>,
    pub resume_latest: bool,
    pub pending_prompts: Vec<String>,
    pub active_session_id: Option<String>,
    pub active_acp_session_id: Option<String>,
    pub session_title: String,
    pub phase: StartPhase,
    pub run_status: RunStatusKind,
    pub error_message: Option<String>,
    pub models: Vec<ConfigOption>,
    pub selected_model: String,
    pub model_config_id: Option<String>,
    pub modes: Vec<ConfigOption>,
    pub selected_mode: String,
    pub mode_config_id: Option<String>,
    pub recent_sessions: Vec<RecentSessionEntry>,
    pub messages: Vec<TranscriptEntry>,
    pub streaming_delta: String,
    pub pending_approval: Option<PendingApproval>,
    pub file_suggestions: Vec<String>,
    pub prompt_history: Vec<String>,
    pub next_request_id: u64,
    pub last_service_connected: Option<bool>,
    pub dirty: bool,
}

impl From<&StartInitRequest> for StartSession {
    fn from(request: &StartInitRequest) -> Self {
        let agents = ConfiguredAgentList::default().0;
        let selected_agent_id = request
            .agent
            .as_deref()
            .and_then(|wanted| agents.iter().find(|a| a.id.eq_ignore_ascii_case(wanted)))
            .or_else(|| agents.iter().find(|a| a.installed))
            .or_else(|| agents.first())
            .map_or_else(|| "claude".to_string(), |agent| agent.id.clone());
        let workspace = if request.workspace.trim().is_empty() {
            env::current_dir()
                .map(|path| path.to_string_lossy().into_owned())
                .unwrap_or_else(|_| ".".to_string())
        } else {
            request.workspace.clone()
        };
        let git_branch = Option::<String>::from(GitBranchLookup(PathBuf::from(&workspace)));
        let mut session = Self {
            workspace,
            git_branch,
            agents,
            selected_agent_id,
            requested_model: request.model.clone(),
            requested_mode: request.mode.clone(),
            resume_latest: request.resume_latest,
            pending_prompts: request.initial_prompt.clone().into_iter().collect(),
            active_session_id: None,
            active_acp_session_id: request.resume.clone(),
            session_title: String::new(),
            phase: StartPhase::Welcome,
            run_status: RunStatusKind::Idle,
            error_message: None,
            models: Vec::new(),
            selected_model: request.model.clone().unwrap_or_default(),
            model_config_id: None,
            modes: Vec::new(),
            selected_mode: request.mode.clone().unwrap_or_default(),
            mode_config_id: None,
            recent_sessions: Vec::new(),
            messages: Vec::new(),
            streaming_delta: String::new(),
            pending_approval: None,
            file_suggestions: Vec::new(),
            prompt_history: Vec::new(),
            next_request_id: 1,
            last_service_connected: None,
            dirty: true,
        };
        if let Some(prompt) = request.initial_prompt.as_deref() {
            let trimmed = prompt.trim();
            if !trimmed.is_empty() {
                session.prompt_history.push(trimmed.to_string());
                session.messages.push(TranscriptEntry {
                    kind: TranscriptKind::User,
                    title: String::new(),
                    body: trimmed.to_string(),
                    is_error: false,
                });
            }
        }
        session
    }
}

struct ConfiguredAgentList(Vec<ConfiguredAgent>);

impl Default for ConfiguredAgentList {
    fn default() -> Self {
        const MAX_SETTINGS_BYTES: u64 = 4 * 1024 * 1024;
        let settings_path =
            PathBuf::from(vmux_profile::SettingsFile(&vmux_profile::Paths::from(())));
        let settings = String::try_from(BoundedSymlink(settings_path.as_ref(), MAX_SETTINGS_BYTES))
            .ok()
            .map(|raw| AgentSettings::from_ron(&raw))
            .unwrap_or_default();
        let configs: Vec<AcpAgentConfig> = if settings.acp.is_empty() {
            AgentSettings::default().acp
        } else {
            settings.acp
        };
        Self(
            configs
                .into_iter()
                .map(|config| {
                    let trimmed = config.command.trim();
                    let installed =
                        !trimmed.is_empty() && Executable::try_from(trimmed).ok().is_some();
                    ConfiguredAgent {
                        id: config.id,
                        name: config.name,
                        command: config.command,
                        args: config.args,
                        env: config.env,
                        installed,
                    }
                })
                .collect(),
        )
    }
}

struct GitBranchLookup(PathBuf);

impl From<GitBranchLookup> for Option<String> {
    fn from(lookup: GitBranchLookup) -> Self {
        let mut current = Some(lookup.0.as_path());
        let mut head_path = None;
        while let Some(dir) = current {
            let git_entry = dir.join(".git");
            if let Ok(LinkMetadata(meta)) = LinkMetadata::try_from(git_entry.as_path()) {
                if meta.is_dir() {
                    head_path = Some(git_entry.join("HEAD"));
                    break;
                }
                if meta.file_type().is_file() {
                    let content =
                        String::try_from(BoundedRegular(git_entry.as_ref(), 4096)).ok()?;
                    let raw = content.trim().strip_prefix("gitdir:")?.trim();
                    let git_dir = if Path::new(raw).is_absolute() {
                        PathBuf::from(raw)
                    } else {
                        dir.join(raw)
                    };
                    head_path = Some(git_dir.join("HEAD"));
                    break;
                }
                return None;
            }
            current = dir.parent();
        }
        let head_path = head_path?;
        let content = String::try_from(BoundedSymlink(head_path.as_ref(), 4096)).ok()?;
        let line = content.trim();
        if let Some(reference) = line.strip_prefix("ref: refs/heads/") {
            return Some(reference.to_string());
        }
        if let Some(reference) = line.strip_prefix("ref: ") {
            return Some(reference.to_string());
        }
        let short: String = line.chars().take(7).collect();
        (short.chars().count() == 7).then_some(short)
    }
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use std::ffi::CString;
    use std::fs;

    use super::GitBranchLookup;

    #[test]
    fn git_branch_rejects_oversized_head() {
        let temp = vmux_test::TempDir::new("vmux-tui-start-state").unwrap();
        let git_dir = temp.path().join(".git");
        fs::create_dir_all(&git_dir).unwrap();
        fs::write(
            git_dir.join("HEAD"),
            format!("ref: refs/heads/{}", "a".repeat(5000)),
        )
        .unwrap();
        assert_eq!(
            Option::<String>::from(GitBranchLookup(temp.path().to_path_buf())),
            None
        );
    }

    #[cfg(unix)]
    #[test]
    fn git_branch_does_not_block_on_fifo_head() {
        let temp = vmux_test::TempDir::new("vmux-tui-start-state").unwrap();
        let git_dir = temp.path().join(".git");
        fs::create_dir_all(&git_dir).unwrap();
        let head = git_dir.join("HEAD");
        let c_head = CString::new(head.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c_head.as_ptr(), 0o600) }, 0);
        assert_eq!(
            Option::<String>::from(GitBranchLookup(temp.path().to_path_buf())),
            None
        );
    }
}
