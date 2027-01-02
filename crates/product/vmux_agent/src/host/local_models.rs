use std::path::Path;
use std::time::Duration;

use crate::AcpAgentConfig;
use crate::host::acp::environment::{AcpEnvConfig, LoopbackEndpoint, ProcessAcpEnv};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::query::{QueryData, QueryFilter};
use vmux_api::command_bar::{AgentModels, CommandBarPage, ProviderHealth};
use vmux_api::session::{AgentManagerRoute, ModelOptionEntry};
use vmux_ecs::time::{
    Clock, DeadlinePlugin, Instant, Throttle, ThrottleDecision, ThrottlePolicy, TrailingThrottle,
};
use vmux_ecs::{
    DomainSet, OperationBundle, OperationRetained, OperationState, OperationTarget, PipelinePlugin,
};
use vmux_i18n::{TranslationValue, translate, translate_with};
use vmux_job::WorkerTaskFailed;
use vmux_manifest::command::{ContributedAgentModels, ContributedPage};
use vmux_os::installer::http::{LoopbackGet, LoopbackGetOutcome};

const PROBE_INTERVAL: Duration = Duration::from_secs(15);
const PROBE_POLICY: ThrottlePolicy = ThrottlePolicy {
    interval: PROBE_INTERVAL,
    leading: true,
    trailing: true,
};
const PROBE_LIMIT_BYTES: usize = 256 * 1024;

struct LocalModelProbeDeadline;

pub(super) struct LocalModelsPlugin;

impl Plugin for LocalModelsPlugin {
    fn build(&self, app: &mut App) {
        app.world_mut()
            .get_resource_or_insert_with(|| AcpEnvConfig::from(ProcessAcpEnv));
        app.add_plugins((
            PipelinePlugin,
            DeadlinePlugin::<LocalModelProbeDeadline>::default(),
        ))
        .add_message::<RefreshLocalModels>()
        .add_systems(Startup, spawn_endpoints)
        .add_systems(
            Update,
            (
                (receive_probes, schedule_probes)
                    .chain()
                    .before(vmux_job::JobSet::Submit),
                publish_providers.in_set(DomainSet::Command),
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
    pub(crate) probing: bool,
}

#[derive(Component)]
struct LocalModelProbe;

#[derive(Clone, Copy)]
pub(in crate::host) struct LocalAgentAllowed(pub(in crate::host) bool);

impl From<(&str, Option<&AcpAgentConfig>, Option<&AcpEnvConfig>)> for LocalAgentAllowed {
    fn from(
        (agent_id, config, env): (&str, Option<&AcpAgentConfig>, Option<&AcpEnvConfig>),
    ) -> Self {
        let lower = agent_id.trim().to_ascii_lowercase();
        let is_ollama = lower == "ollama" || lower.starts_with("ollama:");
        let is_lmstudio =
            matches!(lower.as_str(), "lmstudio" | "lm-studio") || lower.starts_with("lmstudio:");
        let env_value = |var: &str| {
            env.and_then(|env| match var {
                "VMUX_OLLAMA_URL" => env.ollama_url.as_deref(),
                "OLLAMA_HOST" => env.ollama_host.as_deref(),
                "VMUX_LMSTUDIO_URL" => env.lmstudio_url.as_deref(),
                _ => None,
            })
        };
        let env_allows = |vars: &[&str], cfg: Option<&AcpAgentConfig>| {
            let config_env = cfg.map(|c| c.env.as_slice()).unwrap_or_default();
            for var in vars {
                if config_env.iter().any(|(key, value)| {
                    key.eq_ignore_ascii_case(var)
                        && !value.trim().is_empty()
                        && !bool::from(LoopbackEndpoint(value))
                }) {
                    return false;
                }
                if let Some(value) = env_value(var)
                    && !value.trim().is_empty()
                    && !bool::from(LoopbackEndpoint(value))
                {
                    return false;
                }
            }
            true
        };
        let is_llm_base_url_key = |key: &str| {
            "OPENAI_BASE_URL|OPENAI_API_BASE|ANTHROPIC_BASE_URL|OLLAMA_HOST|OLLAMA_BASE_URL|VMUX_OLLAMA_URL|VMUX_LMSTUDIO_URL|LMSTUDIO_BASE_URL|GEMINI_BASE_URL|MISTRAL_BASE_URL|MISTRAL_API_BASE|LITELLM_BASE_URL|LLM_BASE_URL|API_BASE_URL|BASE_URL"
                .split('|')
                .any(|candidate| key.eq_ignore_ascii_case(candidate))
        };
        if is_ollama && !env_allows(&["VMUX_OLLAMA_URL", "OLLAMA_HOST"], config) {
            return Self(false);
        }
        if is_lmstudio && !env_allows(&["VMUX_LMSTUDIO_URL"], config) {
            return Self(false);
        }
        if is_ollama
            || is_lmstudio
            || matches!(lower.as_str(), "llama-cpp" | "llamacpp" | "local")
            || lower.starts_with("local-")
        {
            return Self(true);
        }
        let Some(config) = config else {
            return Self(false);
        };
        let has_remote_llm_env = config.env.iter().any(|(key, value)| {
            is_llm_base_url_key(key)
                && !value.trim().is_empty()
                && !bool::from(LoopbackEndpoint(value))
        });
        if has_remote_llm_env {
            return Self(false);
        }
        let command = Path::new(&config.command)
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(config.command.as_str())
            .to_ascii_lowercase();
        if matches!(command.as_str(), "ollama" | "lms" | "llama-server") {
            return Self(env_allows(
                &["VMUX_OLLAMA_URL", "OLLAMA_HOST", "VMUX_LMSTUDIO_URL"],
                Some(config),
            ));
        }
        Self(
            config
                .args
                .iter()
                .any(|arg| bool::from(LoopbackEndpoint(arg)))
                || config.env.iter().any(|(key, value)| {
                    is_llm_base_url_key(key) && bool::from(LoopbackEndpoint(value))
                }),
        )
    }
}

fn spawn_endpoints(
    env: Res<AcpEnvConfig>,
    existing: Query<(), With<LocalProviderEndpoint>>,
    mut commands: Commands,
) {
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
            .filter_map(|var| match *var {
                "VMUX_OLLAMA_URL" => env.ollama_url.as_deref(),
                "OLLAMA_HOST" => env.ollama_host.as_deref(),
                "VMUX_LMSTUDIO_URL" => env.lmstudio_url.as_deref(),
                _ => None,
            })
            .map(str::trim)
            .find(|t| !t.is_empty() && bool::from(LoopbackEndpoint(t)))
            .map(|t| {
                if t.starts_with("http://") || t.starts_with("https://") {
                    t.to_string()
                } else {
                    format!("http://{t}")
                }
            })
            .unwrap_or_else(|| default_url.to_string());
        let probe_url = format!("{}{path}", base_url.trim_end_matches('/'));
        commands.spawn((
            Name::new(format!("Local provider {name}")),
            LocalProviderEndpoint {
                id: id.into(),
                name: name.into(),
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
    mut endpoints: Query<(Entity, &LocalProviderEndpoint, &mut LocalProviderStatus)>,
    clock: Option<Res<Clock>>,
    mut throttles: Query<&mut Throttle<LocalModelProbeDeadline>>,
    mut commands: Commands,
) {
    let forced = refreshes.read().count() > 0;
    let now = clock.as_deref().map_or_else(Instant::now, Instant::from);
    for (entity, endpoint, mut status) in &mut endpoints {
        if status.probing {
            continue;
        }
        if forced && let Ok(mut throttle) = throttles.get_mut(entity) {
            (throttle.last_fired, throttle.trailing_due) = (None, None);
        }
        if !ThrottleDecision::from((&mut throttles, &mut commands, entity, PROBE_POLICY, now))
            .fire_now
        {
            continue;
        }
        status.probing = true;
        commands.spawn((
            Name::new(format!("Probe local models {}", endpoint.id)),
            OperationBundle::named("acp.local_models").running(),
            OperationRetained,
            OperationTarget::new(entity),
            LocalModelProbe,
            LoopbackGet {
                url: endpoint.probe_url.clone(),
                limit: PROBE_LIMIT_BYTES,
            },
        ));
    }
}

type ProbeOut = LoopbackGetOutcome;
type ProbeFailed = WorkerTaskFailed<ProbeOut>;

#[derive(QueryData)]
struct ProbeRow {
    entity: Entity,
    target: &'static OperationTarget,
    state: &'static OperationState,
    outcome: Option<&'static ProbeOut>,
}

#[derive(QueryFilter)]
struct ProbeFilter {
    _probe: With<LocalModelProbe>,
    _done: Or<(With<ProbeOut>, With<ProbeFailed>)>,
}

fn receive_probes(
    probes: Populated<ProbeRow, ProbeFilter>,
    mut endpoints: Query<(&LocalProviderEndpoint, &mut LocalProviderStatus)>,
    clock: Option<Res<Clock>>,
    mut throttles: Query<&mut Throttle<LocalModelProbeDeadline>>,
    mut commands: Commands,
) {
    let now = clock.as_deref().map_or_else(Instant::now, Instant::from);
    for probe in &probes {
        if *probe.state != OperationState::Running {
            continue;
        }
        commands.entity(probe.entity).despawn();
        let Ok((endpoint, mut status)) = endpoints.get_mut(probe.target.entity()) else {
            continue;
        };
        status.probing = false;
        let _ = TrailingThrottle::from((
            &mut throttles,
            &mut commands,
            probe.target.entity(),
            PROBE_POLICY,
            now,
        ));
        let parsed = match probe.outcome {
            Some(LoopbackGetOutcome(Ok(bytes))) => bytes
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
    endpoints: Populated<(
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
        let url = String::from(AgentManagerRoute {
            scheme: "vmux",
            agent: &endpoint.id,
        });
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
    use vmux_os::installer::http::HttpBytes;

    #[test]
    fn local_provider_detection_allows_local_and_blocks_cloud() {
        assert!(LocalAgentAllowed::from(("ollama", None, None)).0);
        assert!(LocalAgentAllowed::from(("lmstudio", None, None)).0);
        assert!(!LocalAgentAllowed::from(("claude", None, None)).0);
        assert!(!LocalAgentAllowed::from(("codex", None, None)).0);
        assert!(!LocalAgentAllowed::from(("gemini", None, None)).0);

        let custom_local = AcpAgentConfig {
            id: "custom-vibe".into(),
            name: "Local Vibe".into(),
            command: "vibe-acp".into(),
            args: vec![],
            env: vec![("OPENAI_BASE_URL".into(), "http://127.0.0.1:11434/v1".into())],
            cwd: None,
            version: None,
        };
        assert!(LocalAgentAllowed::from(("custom-vibe", Some(&custom_local), None)).0);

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
        assert!(!LocalAgentAllowed::from(("spoofed", Some(&spoofed_url), None)).0);

        let remote_ollama = AcpAgentConfig {
            id: "ollama".into(),
            name: "Remote Ollama".into(),
            command: "ollama".into(),
            args: vec![],
            env: vec![("OLLAMA_HOST".into(), "https://remote.example:11434".into())],
            cwd: None,
            version: None,
        };
        assert!(!LocalAgentAllowed::from(("ollama", Some(&remote_ollama), None)).0);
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
            LoopbackGetOutcome(Ok(HttpBytes(Some(body)))),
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
            LoopbackGetOutcome(Ok(HttpBytes(Some(body)))),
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
            LoopbackGetOutcome(Err("connection refused".into())),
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
