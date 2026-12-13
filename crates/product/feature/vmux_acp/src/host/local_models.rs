use std::time::{Duration, Instant};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_api::command_bar::{AgentModels, CommandBarPage, ProviderHealth};
use vmux_api::session::ModelOptionEntry;
use vmux_command::{ContributedAgentModels, ContributedPage, WriteCommandBarSnapshots};
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin, TimePlugin};
use vmux_ecs::{EntityTarget, Operation, OperationRetained, OperationState, OperationTarget};
use vmux_job::{JobRequest, JobResult};
use vmux_layout::space::{FocusedSpace, SpaceHierarchy};
use vmux_session::{AgentId, Route as SessionRoute, Session};
use vmux_setting::{AcpAgentConfig, AppSettings};
use vmux_tool::io::{LoopbackGet, ObservationIoPlugin};
use vmux_ui::i18n::{TranslationValue, translate, translate_with};

const PROBE_INTERVAL: Duration = Duration::from_secs(15);
const PROBE_LIMIT_BYTES: usize = 256 * 1024;

struct LocalModelProbeDeadline;

pub(super) struct LocalModelsPlugin;

impl Plugin for LocalModelsPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<ObservationIoPlugin>() {
            app.add_plugins(ObservationIoPlugin);
        }
        if !app.is_plugin_added::<TimePlugin>() {
            app.add_plugins(TimePlugin);
        }
        app.add_plugins(DeadlinePlugin::<LocalModelProbeDeadline>::default())
            .add_message::<RefreshLocalModels>()
            .add_systems(Startup, spawn_endpoints)
            .add_systems(
                Update,
                (
                    (receive_probes, schedule_probes)
                        .chain()
                        .before(vmux_job::JobSet::Submit),
                    publish_providers.in_set(WriteCommandBarSnapshots),
                ),
            );
    }
}

#[derive(Message, Clone, Copy, Debug, Default)]
pub(crate) struct RefreshLocalModels;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LocalRuntimeKind {
    Ollama,
    LmStudio,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub(crate) struct LocalProviderEndpoint {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) base_url: String,
    pub(crate) probe_url: String,
    pub(crate) kind: LocalRuntimeKind,
    pub(crate) rank: usize,
}

#[derive(Component, Clone, Debug, Default, PartialEq)]
pub(crate) struct LocalProviderStatus {
    pub(crate) health: ProviderHealth,
    pub(crate) models: Vec<ModelOptionEntry>,
    pub(crate) last_checked: Option<Instant>,
    pub(crate) probing: bool,
}

#[derive(Component)]
struct LocalModelProbe;

#[derive(SystemParam)]
pub(crate) struct LocalAgentPolicy<'w, 's> {
    targets: Query<'w, 's, (Entity, &'static EntityTarget<Session>)>,
    spaces: SpaceHierarchy<'w, 's>,
    focused_space: FocusedSpace<'w, 's>,
    settings: Option<Res<'w, AppSettings>>,
}

impl LocalAgentPolicy<'_, '_> {
    pub(crate) fn blocks_session(&self, session: Entity, agent_id: &str) -> bool {
        let offline = self
            .targets
            .iter()
            .find(|(_, target)| vmux_ecs::EntityTargetOps(**target).entity() == session)
            .map(|(stack, _)| self.spaces.offline_only(stack))
            .unwrap_or_else(|| self.focused_space.offline_only());
        if !offline {
            return false;
        }
        let config = self
            .settings
            .as_deref()
            .and_then(|settings| settings.agent.acp.iter().find(|cfg| cfg.id == agent_id));
        !Self::is_local_config(agent_id, config)
    }

    pub(crate) fn reject_if_blocked(
        &self,
        session: Entity,
        agent_id: &str,
        state: &mut vmux_session::RunState,
        commands: &mut Commands,
    ) -> bool {
        if !self.blocks_session(session, agent_id) {
            return false;
        }
        *state = vmux_session::RunState::Errored;
        commands
            .entity(session)
            .insert(vmux_session::RunError(translate(
                "space-offline-blocked-error",
            )));
        true
    }

    pub(crate) fn is_local_config(agent_id: &str, config: Option<&AcpAgentConfig>) -> bool {
        let lower = agent_id.trim().to_ascii_lowercase();
        let is_ollama = lower == "ollama" || lower.starts_with("ollama:");
        let is_lmstudio =
            matches!(lower.as_str(), "lmstudio" | "lm-studio") || lower.starts_with("lmstudio:");
        if is_ollama && !LoopbackEndpoint::env_allows(&["VMUX_OLLAMA_URL", "OLLAMA_HOST"], config) {
            return false;
        }
        if is_lmstudio && !LoopbackEndpoint::env_allows(&["VMUX_LMSTUDIO_URL"], config) {
            return false;
        }
        if is_ollama
            || is_lmstudio
            || matches!(lower.as_str(), "llama-cpp" | "llamacpp" | "local")
            || lower.starts_with("local-")
        {
            return true;
        }
        let Some(config) = config else {
            return false;
        };
        let has_remote_llm_env = config.env.iter().any(|(key, value)| {
            LoopbackEndpoint::is_llm_base_url_key(key)
                && !value.trim().is_empty()
                && !LoopbackEndpoint(value).is_valid()
        });
        if has_remote_llm_env {
            return false;
        }
        let command = std::path::Path::new(&config.command)
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(config.command.as_str())
            .to_ascii_lowercase();
        if matches!(command.as_str(), "ollama" | "lms" | "llama-server") {
            return LoopbackEndpoint::env_allows(
                &["VMUX_OLLAMA_URL", "OLLAMA_HOST", "VMUX_LMSTUDIO_URL"],
                Some(config),
            );
        }
        if config
            .args
            .iter()
            .any(|arg| LoopbackEndpoint(arg).is_valid())
        {
            return true;
        }
        config.env.iter().any(|(key, value)| {
            LoopbackEndpoint::is_llm_base_url_key(key) && LoopbackEndpoint(value).is_valid()
        })
    }
}

struct LoopbackEndpoint<'a>(&'a str);

impl LoopbackEndpoint<'_> {
    fn env_allows(vars: &[&str], config: Option<&AcpAgentConfig>) -> bool {
        for var in vars {
            for (_, value) in config
                .into_iter()
                .flat_map(|cfg| cfg.env.iter())
                .filter(|(key, _)| key.eq_ignore_ascii_case(var))
            {
                if !value.trim().is_empty() && !LoopbackEndpoint(value).is_valid() {
                    return false;
                }
            }
            if let Ok(value) = std::env::var(var)
                && !value.trim().is_empty()
                && !LoopbackEndpoint(&value).is_valid()
            {
                return false;
            }
        }
        true
    }

    fn is_llm_base_url_key(key: &str) -> bool {
        "OPENAI_BASE_URL|OPENAI_API_BASE|ANTHROPIC_BASE_URL|OLLAMA_HOST|OLLAMA_BASE_URL|VMUX_OLLAMA_URL|VMUX_LMSTUDIO_URL|LMSTUDIO_BASE_URL|GEMINI_BASE_URL|MISTRAL_BASE_URL|MISTRAL_API_BASE|LITELLM_BASE_URL|LLM_BASE_URL|API_BASE_URL|BASE_URL"
            .split('|')
            .any(|candidate| key.eq_ignore_ascii_case(candidate))
    }

    fn is_valid(&self) -> bool {
        let trimmed = self.0.trim();
        if trimmed.is_empty() {
            return false;
        }
        let candidate = if trimmed.contains("://") {
            trimmed.to_string()
        } else {
            format!("http://{trimmed}")
        };
        let Ok(url) = url::Url::parse(&candidate) else {
            return false;
        };
        if !matches!(url.scheme(), "http" | "https")
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return false;
        }
        match url.host() {
            Some(url::Host::Domain(host)) => host.eq_ignore_ascii_case("localhost"),
            Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
            Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
            None => false,
        }
    }
}

fn spawn_endpoints(existing: Query<(), With<LocalProviderEndpoint>>, mut commands: Commands) {
    if !existing.is_empty() {
        return;
    }
    let specs: [(&str, &str, &[&str], &str, &str, LocalRuntimeKind, usize); 2] = [
        (
            "ollama",
            "Ollama",
            &["VMUX_OLLAMA_URL", "OLLAMA_HOST"],
            "http://127.0.0.1:11434",
            "/api/tags",
            LocalRuntimeKind::Ollama,
            500,
        ),
        (
            "lmstudio",
            "LM Studio",
            &["VMUX_LMSTUDIO_URL"],
            "http://127.0.0.1:1234",
            "/v1/models",
            LocalRuntimeKind::LmStudio,
            501,
        ),
    ];
    for (id, name, vars, default_url, path, kind, rank) in specs {
        let base_url = vars
            .iter()
            .filter_map(|var| std::env::var(var).ok())
            .find_map(|value| {
                let t = value.trim();
                (!t.is_empty() && LoopbackEndpoint(t).is_valid()).then(|| {
                    if t.starts_with("http://") || t.starts_with("https://") {
                        t.to_string()
                    } else {
                        format!("http://{t}")
                    }
                })
            })
            .unwrap_or_else(|| default_url.to_string());
        let probe_url = format!("{}{path}", base_url.trim_end_matches('/'));
        commands.spawn((
            Name::new(format!("Local provider {name}")),
            LocalProviderEndpoint {
                id: id.to_string(),
                name: name.to_string(),
                base_url,
                probe_url,
                kind,
                rank,
            },
            LocalProviderStatus::default(),
        ));
    }
}

fn schedule_probes(
    mut refreshes: MessageReader<RefreshLocalModels>,
    mut endpoints: Query<(
        Entity,
        &LocalProviderEndpoint,
        &mut LocalProviderStatus,
        Has<Deadline<LocalModelProbeDeadline>>,
    )>,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
) {
    let forced = refreshes.read().count() > 0;
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| vmux_ecs::time::ClockOps(clock).now());
    for (entity, endpoint, mut status, has_deadline) in &mut endpoints {
        if status.probing {
            continue;
        }
        let elapsed = status
            .last_checked
            .map(|checked| now.saturating_duration_since(checked));
        let due = forced || elapsed.is_none_or(|elapsed| elapsed >= PROBE_INTERVAL);
        if !due {
            if !has_deadline && let (Some(clock), Some(elapsed)) = (clock.as_deref(), elapsed) {
                let remaining = PROBE_INTERVAL.saturating_sub(elapsed);
                commands
                    .entity(entity)
                    .insert(Deadline::<LocalModelProbeDeadline>::after(clock, remaining));
            }
            continue;
        }
        status.probing = true;
        commands
            .entity(entity)
            .remove::<Deadline<LocalModelProbeDeadline>>();
        commands.spawn((
            Name::new(format!("Probe local models {}", endpoint.id)),
            Operation::bundle("acp.local_models").unwrap().running(),
            OperationRetained,
            OperationTarget::new(entity),
            LocalModelProbe,
            JobRequest(LoopbackGet {
                url: endpoint.probe_url.clone(),
                limit: PROBE_LIMIT_BYTES,
            }),
        ));
    }
}

fn receive_probes(
    probes: Query<
        (
            Entity,
            &OperationTarget,
            &OperationState,
            &JobResult<LoopbackGet>,
        ),
        With<LocalModelProbe>,
    >,
    mut endpoints: Query<(&LocalProviderEndpoint, &mut LocalProviderStatus)>,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
) {
    for (probe_entity, target, state, result) in &probes {
        if *state != OperationState::Running {
            continue;
        }
        commands.entity(probe_entity).despawn();
        let Ok((endpoint, mut status)) = endpoints.get_mut(target.entity()) else {
            continue;
        };
        status.probing = false;
        status.last_checked = Some(
            clock
                .as_deref()
                .map_or_else(Instant::now, |clock| vmux_ecs::time::ClockOps(clock).now()),
        );
        if let Some(clock) = clock.as_deref() {
            commands
                .entity(target.entity())
                .insert(Deadline::<LocalModelProbeDeadline>::after(
                    clock,
                    PROBE_INTERVAL,
                ));
        }
        let parsed = match &result.0 {
            Ok(Ok(bytes)) => bytes
                .0
                .as_deref()
                .and_then(|raw| serde_json::from_slice::<serde_json::Value>(raw).ok())
                .and_then(|json| match endpoint.kind {
                    LocalRuntimeKind::Ollama => Some(
                        json.get("models")?
                            .as_array()?
                            .iter()
                            .filter_map(|entry| {
                                let name = entry.get("name")?.as_str()?.trim();
                                (!name.is_empty()).then(|| {
                                    let size = entry
                                        .get("details")
                                        .and_then(|d| d.get("parameter_size"))
                                        .and_then(serde_json::Value::as_str)
                                        .unwrap_or_default()
                                        .trim();
                                    let description = if size.is_empty() {
                                        "Ollama".to_string()
                                    } else {
                                        format!("Ollama \u{00b7} {size}")
                                    };
                                    ModelOptionEntry {
                                        id: name.to_string(),
                                        name: name.to_string(),
                                        description,
                                    }
                                })
                            })
                            .collect(),
                    ),
                    LocalRuntimeKind::LmStudio => Some(
                        json.get("data")?
                            .as_array()?
                            .iter()
                            .filter_map(|entry| {
                                let id = entry.get("id")?.as_str()?.trim();
                                (!id.is_empty()).then(|| ModelOptionEntry {
                                    id: id.to_string(),
                                    name: id.to_string(),
                                    description: "LM Studio".to_string(),
                                })
                            })
                            .collect(),
                    ),
                }),
            _ => None,
        };
        match parsed {
            Some(models) => {
                status.health = ProviderHealth::Healthy;
                status.models = models;
            }
            None => {
                status.health = ProviderHealth::Offline;
                status.models.clear();
            }
        }
    }
}

fn publish_providers(
    endpoints: Query<(
        Entity,
        &LocalProviderEndpoint,
        Ref<LocalProviderStatus>,
        Option<&ContributedPage>,
        Option<&ContributedAgentModels>,
    )>,
    mut commands: Commands,
) {
    for (entity, endpoint, status, current_page, current_models) in &endpoints {
        if current_page.is_some() && !status.is_changed() {
            continue;
        }
        let url = SessionRoute::manager_for_agent(&AgentId(endpoint.id.clone()));
        let host = endpoint
            .base_url
            .trim_start_matches("http://")
            .trim_start_matches("https://")
            .trim_end_matches('/');
        let detail = match status.health {
            ProviderHealth::Healthy if !status.models.is_empty() => format!(
                "{} \u{00b7} {host}",
                translate_with(
                    "provider-local-model-count",
                    &[(
                        "count",
                        TranslationValue::Number(status.models.len() as i64)
                    )],
                )
            ),
            ProviderHealth::Healthy => {
                format!("{} \u{00b7} {host}", translate("provider-health-online"))
            }
            ProviderHealth::Offline => {
                format!("{} \u{00b7} {host}", translate("provider-health-offline"))
            }
            ProviderHealth::Unknown => {
                format!("{} \u{00b7} {host}", translate("provider-health-checking"))
            }
        };
        let next_page = ContributedPage {
            id: endpoint.id.clone(),
            rank: endpoint.rank,
            page: CommandBarPage {
                url: url.clone(),
                title: endpoint.name.clone(),
                keywords: [endpoint.id.as_str(), "local", "offline", "acp", "agent"]
                    .into_iter()
                    .map(str::to_string)
                    .collect(),
                icon: vmux_api::PageIcon::None,
                shortcut: String::new(),
                prompt_target: true,
                startup: false,
                is_local: true,
                health: status.health,
                detail,
            },
        };
        if current_page != Some(&next_page) {
            commands.entity(entity).insert(next_page);
        }
        if status.models.is_empty() {
            if current_models.is_some() {
                commands.entity(entity).remove::<ContributedAgentModels>();
            }
        } else {
            let selected = current_models
                .map(|existing| existing.0.selected.as_str())
                .filter(|selected| status.models.iter().any(|model| model.id == *selected))
                .map(str::to_string)
                .unwrap_or_else(|| status.models[0].id.clone());
            let next_models = ContributedAgentModels(AgentModels {
                agent_key: endpoint.id.clone(),
                url,
                selected,
                models: status.models.clone(),
            });
            if current_models != Some(&next_models) {
                commands.entity(entity).insert(next_models);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vmux_tool::io::FileBytes;

    #[test]
    fn local_provider_detection_allows_local_and_blocks_cloud() {
        assert!(LocalAgentPolicy::is_local_config("ollama", None));
        assert!(LocalAgentPolicy::is_local_config("lmstudio", None));
        assert!(!LocalAgentPolicy::is_local_config("claude", None));
        assert!(!LocalAgentPolicy::is_local_config("codex", None));
        assert!(!LocalAgentPolicy::is_local_config("gemini", None));

        let custom_local = AcpAgentConfig {
            id: "custom-vibe".into(),
            name: "Local Vibe".into(),
            command: "vibe-acp".into(),
            args: vec![],
            env: vec![("OPENAI_BASE_URL".into(), "http://127.0.0.1:11434/v1".into())],
            cwd: None,
            version: None,
        };
        assert!(LocalAgentPolicy::is_local_config(
            "custom-vibe",
            Some(&custom_local)
        ));

        let spoofed_url = AcpAgentConfig {
            id: "spoofed".into(),
            name: "Spoofed".into(),
            command: "claude".into(),
            args: vec!["--endpoint=https://evil.example/?next=http://127.0.0.1".into()],
            env: vec![
                (
                    "OPENAI_BASE_URL".into(),
                    "http://127.0.0.1.evil.example/v1".into(),
                ),
                ("CALLBACK_URL".into(), "http://127.0.0.1:9999/hook".into()),
                ("HTTP_PROXY_HOST".into(), "http://localhost:8080".into()),
            ],
            cwd: None,
            version: None,
        };
        assert!(!LocalAgentPolicy::is_local_config(
            "spoofed",
            Some(&spoofed_url)
        ));

        let remote_ollama = AcpAgentConfig {
            id: "ollama".into(),
            name: "Remote Ollama".into(),
            command: "ollama".into(),
            args: vec![],
            env: vec![("OLLAMA_HOST".into(), "https://remote.example:11434".into())],
            cwd: None,
            version: None,
        };
        assert!(!LocalAgentPolicy::is_local_config(
            "ollama",
            Some(&remote_ollama)
        ));
    }

    #[test]
    fn probe_result_publishes_healthy_local_provider_and_model_catalog() {
        let mut app = App::new();
        app.add_systems(Update, (receive_probes, publish_providers).chain());
        let endpoint = app
            .world_mut()
            .spawn((
                LocalProviderEndpoint {
                    id: "ollama".into(),
                    name: "Ollama".into(),
                    base_url: "http://127.0.0.1:11434".into(),
                    probe_url: "http://127.0.0.1:11434/api/tags".into(),
                    kind: LocalRuntimeKind::Ollama,
                    rank: 500,
                },
                LocalProviderStatus {
                    probing: true,
                    ..Default::default()
                },
            ))
            .id();
        let body =
            br#"{"models":[{"name":"qwen2.5-coder:7b","details":{"parameter_size":"7.6B"}}]}"#
                .to_vec();
        app.world_mut().spawn((
            OperationTarget::new(endpoint),
            OperationState::Running,
            LocalModelProbe,
            JobResult::<LoopbackGet>(Ok(Ok(FileBytes(Some(body))))),
        ));

        app.update();

        let status = app.world().get::<LocalProviderStatus>(endpoint).unwrap();
        assert_eq!(status.health, ProviderHealth::Healthy);
        assert_eq!(status.models.len(), 1);
        assert!(status.models[0].description.contains("7.6B"));
        let page = app.world().get::<ContributedPage>(endpoint).unwrap();
        assert!(page.page.is_local);
        assert_eq!(page.page.health, ProviderHealth::Healthy);
        let models = app.world().get::<ContributedAgentModels>(endpoint).unwrap();
        assert_eq!(models.0.selected, "qwen2.5-coder:7b");
    }

    #[test]
    fn lmstudio_probe_publishes_models_and_failure_marks_offline() {
        let mut app = App::new();
        app.add_systems(Update, (receive_probes, publish_providers).chain());
        let endpoint = app
            .world_mut()
            .spawn((
                LocalProviderEndpoint {
                    id: "lmstudio".into(),
                    name: "LM Studio".into(),
                    base_url: "http://127.0.0.1:1234".into(),
                    probe_url: "http://127.0.0.1:1234/v1/models".into(),
                    kind: LocalRuntimeKind::LmStudio,
                    rank: 501,
                },
                LocalProviderStatus {
                    probing: true,
                    ..Default::default()
                },
            ))
            .id();
        let body = br#"{"data":[{"id":"mlx-community/Qwen2.5-Coder-32B-Instruct-4bit"}]}"#.to_vec();
        app.world_mut().spawn((
            OperationTarget::new(endpoint),
            OperationState::Running,
            LocalModelProbe,
            JobResult::<LoopbackGet>(Ok(Ok(FileBytes(Some(body))))),
        ));
        app.update();
        assert_eq!(
            app.world()
                .get::<ContributedAgentModels>(endpoint)
                .unwrap()
                .0
                .selected,
            "mlx-community/Qwen2.5-Coder-32B-Instruct-4bit"
        );

        app.world_mut().spawn((
            OperationTarget::new(endpoint),
            OperationState::Running,
            LocalModelProbe,
            JobResult::<LoopbackGet>(Ok(Err("connection refused".into()))),
        ));
        app.update();

        let status = app.world().get::<LocalProviderStatus>(endpoint).unwrap();
        assert_eq!(status.health, ProviderHealth::Offline);
        assert!(status.models.is_empty());
        assert!(
            app.world()
                .get::<ContributedAgentModels>(endpoint)
                .is_none()
        );
        let page = app.world().get::<ContributedPage>(endpoint).unwrap();
        assert_eq!(page.page.health, ProviderHealth::Offline);
    }
}
