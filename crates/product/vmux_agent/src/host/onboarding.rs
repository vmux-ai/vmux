use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::protocol::ClientMessage;
use vmux_contract::session::onboarding::{
    AgentOption, AuthenticationChosen, ChatAuthenticate, ChatCancelSetup, KeyEntryUiState,
};
use vmux_contract::session::surface::{ProvidersChanged, SessionView, SessionViews};
use vmux_contract::session::{
    AgentId, Authentication, Preparation, PreparationPhase, RunError, RunState, Session, SessionId,
};
use vmux_ecs::{DomainSet, PipelinePlugin, TaskPoll, UiEvent, UiIpcEventPlugin};
use vmux_manifest::settings::DefaultShell;
use vmux_process::LoginShellEnvironment;
use vmux_transport::ServiceRequest;

use super::acp::installed::InstalledAgent;
use super::acp::registry::RegistryAgent;
use crate::AgentSettings;
use crate::platform::{CredentialPresence, CredentialStorageSupport};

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
    views: Populated<(Entity, Option<&PublishedKeyEntry>), With<SessionView>>,
    targets: SessionViews,
    sessions: Query<(&SessionId, &AgentId), With<Session>>,
    mut writer: vmux_ecs::UiStateWriter<KeyEntryUiState>,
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
            KeyEntryUiState {
                agent_id: agent.0.clone(),
                key_variable: String::from(AgentKey(&agent.0)),
                ..Default::default()
            },
        );
    }
}

fn authenticate(
    input: On<UiEvent<ChatAuthenticate>>,
    views: SessionViews,
    mut sessions: Query<(&SessionId, &mut Authentication), With<Session>>,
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
    commands.trigger(AuthenticationChosen { entity: session });
    requests.write(ServiceRequest(ClientMessage::AuthenticateAcpAgent {
        sid: id.0.clone(),
        method_id: method_id.clone(),
    }));
}

fn cancel(
    input: On<UiEvent<ChatCancelSetup>>,
    views: SessionViews,
    mut sessions: Query<(&mut RunState, &Preparation, &Authentication), With<Session>>,
    mut commands: Commands,
) {
    let Some(session) = views.session(input.event().page) else {
        return;
    };
    let Ok((mut state, preparation, authentication)) = sessions.get_mut(session) else {
        return;
    };
    if preparation.phase != PreparationPhase::Inactive || authentication.active {
        *state = RunState::Errored;
        commands
            .entity(session)
            .insert((
                RunError("ACP setup cancelled".into()),
                Authentication::default(),
                Preparation::default(),
                super::page_opener::RetryRequested,
            ))
            .remove::<vmux_ecs::ProcessAnchor>();
    }
}

fn publish(
    agents: Query<(&RegistryAgent, Has<InstalledAgent>)>,
    changed_agents: Query<
        (),
        Or<(
            Added<RegistryAgent>,
            Changed<RegistryAgent>,
            Added<InstalledAgent>,
        )>,
    >,
    mut removed_agents: RemovedComponents<RegistryAgent>,
    mut removed_installed: RemovedComponents<InstalledAgent>,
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
        if !bool::from(&agent.distribution) {
            continue;
        }
        options.push(AgentOption {
            id: agent.id.clone(),
            name: agent.name.clone(),
            icon: agent.icon.clone().unwrap_or_default(),
            installed,
            environment_key: match Option::<&'static str>::from(AgentKey(&agent.id)) {
                Some("ANTHROPIC_API_KEY") => keys.anthropic,
                Some("OPENAI_API_KEY") => keys.openai,
                Some("MISTRAL_API_KEY") => keys.mistral,
                _ => false,
            },
            key_variable: String::from(AgentKey(&agent.id)),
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
            environment_key: match Option::<&'static str>::from(AgentKey(&config.id)) {
                Some("ANTHROPIC_API_KEY") => keys.anthropic,
                Some("OPENAI_API_KEY") => keys.openai,
                Some("MISTRAL_API_KEY") => keys.mistral,
                _ => false,
            },
            key_variable: String::from(AgentKey(&config.id)),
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
        let environment = LoginShellEnvironment::from(shell.as_str()).entries;
        let mut result = AgentCredential::default();
        for (name, value) in environment {
            if value.trim().is_empty() {
                continue;
            }
            match name.as_str() {
                "ANTHROPIC_API_KEY" => result.anthropic = true,
                "OPENAI_API_KEY" => result.openai = true,
                "MISTRAL_API_KEY" => result.mistral = true,
                _ => {}
            }
        }
        if CredentialStorageSupport::from(()).0 {
            for agent in ["claude-acp", "codex-acp", "mistral-vibe"] {
                let key_lookup = AgentKey(agent);
                if CredentialPresence::from(
                    Option::<&'static str>::from(key_lookup).unwrap_or_default(),
                )
                .0
                {
                    result = AgentCredential::from((result, key_lookup));
                }
            }
        }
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

#[derive(Clone, Copy)]
pub(super) struct AgentKey<'a>(pub(super) &'a str);

impl From<AgentKey<'_>> for Option<&'static str> {
    fn from(key: AgentKey<'_>) -> Self {
        match key.0 {
            "claude" | "claude-acp" => Some("ANTHROPIC_API_KEY"),
            "codex" | "codex-acp" => Some("OPENAI_API_KEY"),
            "vibe" | "vibe-acp" | "mistral-vibe" => Some("MISTRAL_API_KEY"),
            _ => None,
        }
    }
}

impl From<AgentKey<'_>> for String {
    fn from(key: AgentKey<'_>) -> Self {
        if CredentialStorageSupport::from(()).0 {
            Option::<&'static str>::from(key).unwrap_or_default().into()
        } else {
            Self::new()
        }
    }
}

impl From<(AgentCredential, AgentKey<'_>)> for AgentCredential {
    fn from((mut keys, key): (AgentCredential, AgentKey<'_>)) -> Self {
        match Option::<&'static str>::from(key) {
            Some("ANTHROPIC_API_KEY") => keys.anthropic = true,
            Some("OPENAI_API_KEY") => keys.openai = true,
            Some("MISTRAL_API_KEY") => keys.mistral = true,
            _ => {}
        }
        keys
    }
}

#[cfg(test)]
mod tests {
    use vmux_manifest::settings::SettingsLoadSet;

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
            .add_plugins(vmux_ecs::UiStatePlugin::<KeyEntryUiState>::default())
            .add_systems(Startup, DeferredSettings::load.in_set(SettingsLoadSet))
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
