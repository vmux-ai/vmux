use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_contract::session::onboarding::AgentOption;
use vmux_contract::session::surface::ProvidersChanged;
use vmux_feature::settings::DefaultShell;

use crate::AgentSettings;
use crate::platform::{CredentialPresence, CredentialRead, CredentialStorageSupport};

use super::acp::registry::RegistryAgent;
use vmux_api::protocol::ClientMessage;
use vmux_contract::session::onboarding::{ChatAuthenticate, ChatCancelSetup};
use vmux_contract::session::{AgentId, RunState, Session, SessionId};
use vmux_ecs::{DomainSet, PipelinePlugin, TaskPoll, UiEvent, UiIpcEventPlugin};
use vmux_transport::ServiceRequest;

pub(super) struct OnboardingPlugin;

impl bevy_app::Plugin for OnboardingPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<ProvidersChanged>()
            .add_message::<ServiceRequest>()
            .add_plugins((
                PipelinePlugin,
                UiIpcEventPlugin::<(ChatAuthenticate, ChatCancelSetup)>::default(),
            ))
            .add_observer(authenticate)
            .add_observer(cancel)
            .add_systems(PostStartup, capture)
            .add_systems(
                Update,
                (
                    (receive, ApplyDeferred).chain().in_set(AvailabilitySet),
                    (support, publish).in_set(ProjectionSet),
                )
                    .chain()
                    .in_set(DomainSet::Domain),
            );
    }
}

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct AvailabilitySet;

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct ProjectionSet;

#[derive(Component)]
struct PublishedKeyEntry(SessionId, AgentId);

fn support(
    views: Populated<
        (Entity, Option<&PublishedKeyEntry>),
        With<vmux_contract::session::surface::SessionView>,
    >,
    targets: vmux_contract::session::surface::SessionViews,
    sessions: Query<(&SessionId, &AgentId), With<Session>>,
    mut writer: vmux_ecs::UiStateWriter<vmux_contract::session::onboarding::KeyEntryUiState>,
    mut commands: Commands,
) {
    for (view, previous) in &views {
        let Some(entity) = targets.session(view) else {
            continue;
        };
        let Ok((session, agent)) = sessions.get(entity) else {
            continue;
        };
        if previous.is_some_and(|prev| &prev.0 == session && &prev.1 == agent) {
            continue;
        }
        commands
            .entity(view)
            .insert(PublishedKeyEntry(session.clone(), agent.clone()));
        writer.push(
            view,
            vmux_contract::session::onboarding::KeyEntryUiState {
                agent_id: agent.0.clone(),
                key_variable: AgentKey(&agent.0).input_variable(),
                ..Default::default()
            },
        );
    }
}

fn authenticate(
    input: On<UiEvent<ChatAuthenticate>>,
    views: vmux_contract::session::surface::SessionViews,
    mut sessions: Query<(&SessionId, &mut vmux_contract::session::Authentication), With<Session>>,
    mut requests: MessageWriter<ServiceRequest>,
    mut commands: Commands,
) {
    let Some(session) = views.session(input.event_target()) else {
        return;
    };
    let Ok((id, mut authentication)) = sessions.get_mut(session) else {
        return;
    };
    if !authentication.active {
        return;
    }
    let method_id = &input.event().payload.method_id;
    if authentication.pending
        || !authentication
            .methods
            .iter()
            .any(|method| &method.id == method_id)
    {
        return;
    }
    authentication.pending = true;
    commands.trigger(vmux_contract::session::onboarding::AuthenticationChosen { entity: session });
    requests.write(ServiceRequest(ClientMessage::AuthenticateAcpAgent {
        sid: id.0.clone(),
        method_id: method_id.clone(),
    }));
}

fn cancel(
    input: On<UiEvent<ChatCancelSetup>>,
    views: vmux_contract::session::surface::SessionViews,
    mut sessions: Query<
        (
            &mut RunState,
            &vmux_contract::session::Preparation,
            &vmux_contract::session::Authentication,
        ),
        With<Session>,
    >,
    mut commands: Commands,
) {
    let Some(session) = views.session(input.event().page) else {
        return;
    };
    let Ok((mut state, preparation, authentication)) = sessions.get_mut(session) else {
        return;
    };
    if preparation.phase != vmux_contract::session::PreparationPhase::Inactive
        || authentication.active
    {
        *state = RunState::Errored;
        commands
            .entity(session)
            .insert((
                vmux_contract::session::RunError("ACP setup cancelled".into()),
                vmux_contract::session::Authentication::default(),
                vmux_contract::session::Preparation::default(),
                super::page_opener::RetryRequested,
            ))
            .remove::<vmux_ecs::ProcessAnchor>();
    }
}

fn publish(
    agents: Query<(&RegistryAgent, Has<super::acp::installed::InstalledAgent>)>,
    changed_agents: Query<
        (),
        Or<(
            Added<RegistryAgent>,
            Changed<RegistryAgent>,
            Added<super::acp::installed::InstalledAgent>,
        )>,
    >,
    mut removed_agents: RemovedComponents<RegistryAgent>,
    mut removed_installed: RemovedComponents<super::acp::installed::InstalledAgent>,
    settings: Query<Ref<AgentSettings>>,
    mut updates: MessageWriter<ProvidersChanged>,
    keys: Query<&AgentCredential>,
    changed_keys: Query<(), Or<(Added<AgentCredential>, Changed<AgentCredential>)>>,
) {
    let Some(settings) = settings.iter().next() else {
        return;
    };
    let removed_agent = removed_agents.read().count() > 0;
    let removed_install = removed_installed.read().count() > 0;
    let dirty = settings.is_changed()
        || !changed_agents.is_empty()
        || removed_agent
        || removed_install
        || !changed_keys.is_empty();
    if !dirty {
        return;
    }
    let keys = keys.single().copied().unwrap_or_default();
    let mut options = Vec::new();
    for (agent, installed) in &agents {
        if !agent.distribution.installable() {
            continue;
        }
        options.push(AgentOption {
            id: agent.id.clone(),
            name: agent.name.clone(),
            icon: agent.icon.clone().unwrap_or_default(),
            installed,
            environment_key: AgentKey(&agent.id).available(keys),
            key_variable: AgentKey(&agent.id).input_variable(),
        });
    }
    for config in &settings.acp {
        if config.command.is_empty() || options.iter().any(|agent| agent.id == config.id) {
            continue;
        }
        options.push(AgentOption {
            id: config.id.clone(),
            name: config.name.clone(),
            installed: true,
            environment_key: AgentKey(&config.id).available(keys),
            key_variable: AgentKey(&config.id).input_variable(),
            ..Default::default()
        });
    }
    options.sort_by(|left, right| {
        (right.installed, right.environment_key)
            .cmp(&(left.installed, left.environment_key))
            .then_with(|| left.name.cmp(&right.name))
    });
    updates.write(ProvidersChanged(options));
}

#[derive(Component, Default, Clone, Copy)]
pub(super) struct AgentCredential {
    anthropic: bool,
    openai: bool,
    mistral: bool,
}

#[derive(Component)]
#[component(storage = "SparseSet")]
struct CredentialScan(bevy_tasks::Task<AgentCredential>);

fn capture(
    default_shells: Query<&DefaultShell>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    let shell = default_shells
        .iter()
        .next()
        .map(|s| s.0.clone())
        .unwrap_or_else(|| DefaultShell::default().0);
    let wake = wake
        .as_deref()
        .map(|wake: &vmux_ecs::JobWake| wake.0.clone());
    let task = bevy_tasks::IoTaskPool::get().spawn(async move {
        let result = AgentKey(&shell).capture_shell();
        if let Some(wake) = wake {
            wake.wake();
        }
        result
    });
    commands.spawn((
        Name::new("Agent credential availability"),
        CredentialScan(task),
    ));
}

fn receive(
    mut scans: Populated<(Entity, &mut CredentialScan)>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    for (entity, mut scan) in &mut scans {
        if let Some(keys) = TaskPoll(wake.as_deref()).poll(&mut scan.0) {
            commands
                .entity(entity)
                .remove::<CredentialScan>()
                .insert(keys);
        }
    }
}

pub(super) struct AgentKey<'a>(pub(super) &'a str);

impl AgentKey<'_> {
    pub(super) fn environment(
        &self,
        inherited: &[(String, String)],
        application_data: &std::path::Path,
    ) -> Vec<(String, String)> {
        let mut environment = Vec::new();
        environment.extend(inherited.iter().cloned());
        if let Some(variable) = self.variable() {
            match CredentialRead::try_from((application_data, variable)).map(|value| value.0) {
                Ok(Some(value)) => environment.push((variable.into(), value)),
                Ok(None) => {}
                Err(error) => tracing::warn!("ACP credential could not be read: {error}"),
            }
        }
        environment
    }

    pub(super) fn variable(&self) -> Option<&'static str> {
        match self.0 {
            "claude" | "claude-acp" => Some("ANTHROPIC_API_KEY"),
            "codex" | "codex-acp" => Some("OPENAI_API_KEY"),
            "vibe" | "vibe-acp" | "mistral-vibe" => Some("MISTRAL_API_KEY"),
            _ => None,
        }
    }

    pub(super) fn input_variable(&self) -> String {
        if CredentialStorageSupport::from(()).0 {
            self.variable().unwrap_or_default().into()
        } else {
            String::new()
        }
    }

    pub(super) fn mark_saved(&self, keys: &mut AgentCredential) {
        match self.variable() {
            Some("ANTHROPIC_API_KEY") => keys.anthropic = true,
            Some("OPENAI_API_KEY") => keys.openai = true,
            Some("MISTRAL_API_KEY") => keys.mistral = true,
            _ => {}
        }
    }

    fn capture_shell(&self) -> AgentCredential {
        let environment = vmux_process::LoginShellEnvironment::get(self.0);
        let mut keys = AgentCredential::default();
        for (name, value) in environment {
            if value.trim().is_empty() {
                continue;
            }
            match name.as_str() {
                "ANTHROPIC_API_KEY" => keys.anthropic = true,
                "OPENAI_API_KEY" => keys.openai = true,
                "MISTRAL_API_KEY" => keys.mistral = true,
                _ => {}
            }
        }
        if CredentialStorageSupport::from(()).0 {
            for agent in ["claude-acp", "codex-acp", "mistral-vibe"] {
                let key_lookup = AgentKey(agent);
                if CredentialPresence::from(key_lookup.variable().unwrap_or_default()).0 {
                    key_lookup.mark_saved(&mut keys);
                }
            }
        }
        keys
    }

    fn available(&self, keys: AgentCredential) -> bool {
        match self.0 {
            "claude" | "claude-acp" => keys.anthropic,
            "codex" | "codex-acp" => keys.openai,
            "vibe" | "vibe-acp" | "mistral-vibe" => keys.mistral,
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct DeferredSettings;

    impl DeferredSettings {
        fn load(mut commands: Commands) {
            commands.spawn((Name::new("Default shell"), DefaultShell::default()));
        }
    }

    #[test]
    fn credential_discovery_waits_for_startup_settings() {
        let mut app = App::new();
        app.add_plugins(bevy_app::TaskPoolPlugin::default())
            .add_plugins(vmux_ecs::UiStatePlugin::<
                vmux_contract::session::onboarding::KeyEntryUiState,
            >::default())
            .add_systems(
                Startup,
                DeferredSettings::load.in_set(vmux_feature::settings::SettingsLoadSet),
            )
            .add_plugins(OnboardingPlugin);

        app.update();

        assert!(
            app.world_mut()
                .query::<&DefaultShell>()
                .iter(app.world())
                .next()
                .is_some()
        );
        let mut discovery = app
            .world_mut()
            .query_filtered::<Entity, Or<(With<CredentialScan>, With<AgentCredential>)>>();
        assert_eq!(discovery.iter(app.world()).count(), 1);
    }
}
