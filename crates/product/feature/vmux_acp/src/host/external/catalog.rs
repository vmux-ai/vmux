use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_api::protocol::AcpProviderSession;
use vmux_ecs::EntityTarget;
use vmux_ecs::page::{Activity, PageReady};
use vmux_ecs::profile::CurrentProfile;
use vmux_ecs::service::{ServiceConnected, ServiceMessageAppExt, ServiceRequest};
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin, TimePlugin};
use vmux_session::host::{SessionManagerView, SessionView};
use vmux_session::provider::{
    Capability as CatalogCapability, Discovery as CatalogDiscovery,
    Generation as CatalogGeneration, Origin as CatalogOrigin, Prepared as CatalogPrepared,
    Read as CatalogRead, Source as CatalogSource,
};
use vmux_session::{AgentFamily, AgentId, ProviderSession, Route};
use vmux_setting::AppSettings;
use vmux_tool::ToolInventoryChanged;

use super::text::Timestamp;
use crate::host::acp::AcpPackageChanged;
use crate::host::acp::installed::{Checked, InstalledAgent, InstalledSet};
use crate::host::acp::installed_launch;
use crate::host::acp::registry::RegistryAgent;

mod delivery;
mod prepare;

pub(super) struct CatalogTimeout;

pub(super) struct CatalogPlugin;

impl bevy_app::prelude::Plugin for CatalogPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<vmux_session::provider::ProviderPlugin>() {
            app.add_plugins(vmux_session::provider::ProviderPlugin);
        }
        if !app.is_plugin_added::<TimePlugin>() {
            app.add_plugins(TimePlugin);
        }
        app.add_plugins((
            DeadlinePlugin::<CatalogTimeout>::default(),
            prepare::PreparePlugin,
            delivery::DeliveryPlugin,
        ))
        .add_message::<AcpPackageChanged>()
        .add_message::<ToolInventoryChanged>()
        .add_message::<ServiceRequest>()
        .add_service_message::<AcpCatalogReceived>()
        .configure_sets(
            Update,
            (
                CatalogPhase::Register,
                CatalogPhase::Begin,
                CatalogPhase::Configure.before(installed_launch::PreparationSet),
                CatalogPhase::Prepared.after(installed_launch::PreparationSet),
                CatalogPhase::Delivery,
            )
                .chain()
                .before(CatalogPrepared)
                .after(InstalledSet),
        )
        .add_systems(
            Update,
            (register, refresh, cancel)
                .chain()
                .in_set(CatalogPhase::Register),
        );
        app.world_mut()
            .spawn((CatalogControl::default(), CatalogDiscovery::default()));
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum CatalogPhase {
    Register,
    Begin,
    Configure,
    Prepared,
    Delivery,
}

pub(super) const CATALOG_CONCURRENCY: usize = 2;
pub(super) const CATALOG_REQUEST_TIMEOUT: Duration = Duration::from_secs(32);

#[vmux_api::service_message(AcpSessionCatalog)]
pub(super) struct AcpCatalogReceived {
    pub(super) request_id: u64,
    pub(super) agent_id: String,
    pub(super) agent_name: String,
    pub(super) supported: bool,
    pub(super) sessions: Vec<AcpProviderSession>,
    pub(super) error: Option<String>,
}

#[derive(Component, Default)]
pub(super) struct CatalogControl {
    pub(super) active: bool,
    pub(super) refresh: bool,
    pub(super) generation: u64,
    pub(super) next_request_id: u64,
}

#[derive(Component)]
pub(super) struct CatalogBatch {
    pub(super) generation: u64,
    pub(super) shell: String,
    pub(super) cwd: PathBuf,
}

#[derive(Component)]
pub(super) struct CatalogQueued(pub(super) vmux_api::protocol::ClientMessage);

#[derive(Component)]
pub(super) struct CatalogBinding {
    pub(super) agent: Entity,
}

#[derive(SystemParam)]
pub(super) struct CatalogWitness<'w, 's> {
    pub(super) installed: Query<'w, 's, &'static Checked, With<InstalledAgent>>,
    pub(super) profile: CurrentProfile<'w, 's>,
}

impl CatalogWitness<'_, '_> {
    pub(super) fn accepts(&self, binding: &CatalogBinding, source: &Checked) -> bool {
        crate::host::acp::installed::CheckedOps(source)
            .profile_matches(self.profile.entity(), self.profile.paths())
            && self.installed.get(binding.agent).ok() == Some(source)
    }
}

#[derive(Component)]
pub(super) struct RetiringCatalog;

#[derive(Component)]
pub(super) struct CatalogPreparing {
    pub(super) preparation: Entity,
    pub(super) agent: String,
    pub(super) name: String,
    pub(super) cwd: PathBuf,
}

#[derive(Component)]
pub(super) struct CatalogStarted(pub(super) Instant);

#[derive(Component)]
pub(super) struct AcpCatalogRead;

pub(super) struct AcpCatalogReadOps<'a>(#[allow(dead_code)] pub(super) &'a AcpCatalogRead);

impl AcpCatalogReadOps<'_> {
    pub(super) fn current_cwd() -> Option<PathBuf> {
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_dir())
            .or_else(|| std::env::current_dir().ok().filter(|path| path.is_dir()))
    }
}

pub(super) struct AcpCatalogReceivedOps<'a>(pub(super) &'a AcpCatalogReceived);

impl AcpCatalogReceivedOps<'_> {
    pub(super) fn sessions(&self) -> Vec<ProviderSession> {
        let mut sessions = self
            .0
            .sessions
            .iter()
            .filter(|session| !session.id.trim().is_empty())
            .map(|session| {
                let updated_at = Timestamp::parse(&session.updated_at);
                let name = if session.title.trim().is_empty() {
                    session.id.clone()
                } else {
                    session.title.clone()
                };
                ProviderSession {
                    kind: format!("acp:{}", self.0.agent_id),
                    sid: session.id.clone(),
                    agent: self.0.agent_id.clone(),
                    agent_name: self.0.agent_name.clone(),
                    name: name.clone(),
                    description: String::new(),
                    cwd: session.cwd.clone(),
                    created_at: updated_at,
                    updated_at,
                    conversation_title: name,
                    last_prompt: String::new(),
                    archive: None,
                }
            })
            .collect::<Vec<_>>();
        sessions.sort_by_key(|session| std::cmp::Reverse(session.updated_at));
        sessions
    }
}

fn register(
    agents: Query<&RegistryAgent, With<InstalledAgent>>,
    pending: Query<&RegistryAgent, Without<Checked>>,
    settings: Option<Res<AppSettings>>,
    sources: Query<(Entity, &AgentId, &CatalogOrigin, Option<&Name>), With<CatalogSource>>,
    mut state: Single<&mut CatalogControl>,
    mut commands: Commands,
) {
    let Some(settings) = settings else {
        return;
    };
    let mut registered = HashMap::new();
    for (entity, agent, origin, name) in &sources {
        if *origin == CatalogOrigin::Acp {
            registered.insert(agent.0.as_str(), (entity, name));
        }
    }
    let mut present = HashSet::new();
    let mut installed_families = HashSet::new();
    for agent in &agents {
        present.insert(agent.id.as_str());
        installed_families.insert(AgentFamily::of(&agent.id));
        if let Some((source, name)) = registered.get(agent.id.as_str()) {
            if name.is_none_or(|name| name.as_str() != agent.name) {
                commands
                    .entity(*source)
                    .insert(Name::new(agent.name.clone()));
                state.refresh = true;
            }
            continue;
        }
        commands.spawn((
            CatalogSource,
            CatalogOrigin::Acp,
            CatalogCapability::Unprobed,
            CatalogGeneration(state.generation),
            AgentId(agent.id.clone()),
            Name::new(agent.name.clone()),
        ));
        state.refresh = true;
    }
    for agent in &pending {
        if registered.contains_key(agent.id.as_str()) {
            present.insert(agent.id.as_str());
        }
    }
    for config in &settings.agent.acp {
        if config.command.trim().is_empty()
            || present.contains(config.id.as_str())
            || installed_families.contains(&AgentFamily::of(&config.id))
        {
            continue;
        }
        present.insert(config.id.as_str());
        if let Some((source, name)) = registered.get(config.id.as_str()) {
            if name.is_none_or(|name| name.as_str() != config.name) {
                commands
                    .entity(*source)
                    .insert(Name::new(config.name.clone()));
                state.refresh = true;
            }
            continue;
        }
        commands.spawn((
            CatalogSource,
            CatalogOrigin::Acp,
            CatalogCapability::Unprobed,
            CatalogGeneration(state.generation),
            AgentId(config.id.clone()),
            Name::new(config.name.clone()),
        ));
        state.refresh = true;
    }
    for (agent, (source, _)) in registered {
        if !present.contains(agent) {
            commands.entity(source).insert(RetiringCatalog);
            state.refresh = true;
        }
    }
}

fn refresh(
    activity: Activity<SessionManagerView>,
    provider_pages: Query<
        &vmux_ecs::PageMetadata,
        (
            With<SessionView>,
            With<PageReady>,
            With<vmux_ecs::KeyboardOwner>,
            Without<vmux_layout::hosted_page::SurfaceBlocked>,
        ),
    >,
    connected: Query<Ref<ServiceConnected>>,
    agents: Query<(Ref<RegistryAgent>, Option<Ref<Checked>>)>,
    mut packages: MessageReader<AcpPackageChanged>,
    mut tools: MessageReader<ToolInventoryChanged>,
    mut state: Single<&mut CatalogControl>,
) {
    let present = Activity::present(activity)
        || provider_pages
            .iter()
            .any(|page| matches!(Route::parse(&page.url), Some(Route::Provider { .. })));
    if present != state.active || !present {
        state.refresh = true;
    }
    state.active = present;
    let mut changed = packages.read().count() > 0;
    for change in tools.read() {
        changed |= change.0.is("acp");
    }
    changed |= agents.iter().any(|(agent, checked)| {
        agent.is_changed() || checked.is_some_and(|checked| checked.is_changed())
    });
    changed |= connected.iter().any(|connected| connected.is_added());
    state.refresh |= changed;
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn cancel(
    witness: CatalogWitness,
    connected: Query<(), With<ServiceConnected>>,
    unavailable: Query<(), With<vmux_ecs::service::ServiceUnavailable>>,
    mut state: Single<&mut CatalogControl>,
    mut requests: MessageWriter<ServiceRequest>,
    sources: Query<
        (
            Entity,
            &CatalogOrigin,
            Option<&EntityTarget<CatalogRead>>,
            &CatalogCapability,
            Has<RetiringCatalog>,
        ),
        With<CatalogSource>,
    >,
    operations: Query<
        (
            Entity,
            &ChildOf,
            &CatalogRead,
            &vmux_ecs::OperationState,
            Option<&CatalogStarted>,
            Option<(&CatalogBinding, &Checked)>,
            Has<Deadline<CatalogTimeout>>,
        ),
        With<AcpCatalogRead>,
    >,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
) {
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| vmux_ecs::time::ClockOps(clock).now());
    let online = !connected.is_empty();
    if state.active && !online && !unavailable.is_empty() {
        for (entity, origin, _, capability, _) in &sources {
            if *origin == CatalogOrigin::Acp && *capability != CatalogCapability::Failed {
                commands.entity(entity).insert(CatalogCapability::Failed);
            }
        }
        state.refresh = true;
    }
    for (entity, parent, read, status, started, binding, has_deadline) in &operations {
        if !matches!(
            status,
            vmux_ecs::OperationState::Pending | vmux_ecs::OperationState::Running
        ) {
            continue;
        }
        let elapsed = started.map(|started| now.saturating_duration_since(started.0));
        let timeout = elapsed.is_some_and(|elapsed| elapsed >= CATALOG_REQUEST_TIMEOUT);
        let retiring = sources
            .get(parent.parent())
            .is_ok_and(|(_, _, _, _, retiring)| retiring);
        let revoked = binding.is_some_and(|(binding, source)| !witness.accepts(binding, source));
        if state.active && online && !timeout && !retiring && !revoked {
            if let Some(elapsed) = elapsed
                && !has_deadline
                && let Some(clock) = clock.as_deref()
            {
                commands
                    .entity(entity)
                    .insert(Deadline::<CatalogTimeout>::after(
                        clock,
                        CATALOG_REQUEST_TIMEOUT.saturating_sub(elapsed),
                    ));
            }
            continue;
        }
        state.refresh |= retiring || revoked;
        if started.is_some() && online {
            requests.write(ServiceRequest(
                vmux_api::protocol::ClientMessage::CancelAcpSessionCatalog {
                    request_id: read.wire_id,
                },
            ));
        }
        let status = if timeout {
            vmux_ecs::OperationState::Failed
        } else {
            vmux_ecs::OperationState::Canceled
        };
        commands
            .entity(entity)
            .insert(status)
            .remove::<(CatalogQueued, Deadline<CatalogTimeout>)>();
        if !online {
            state.refresh = true;
        }
        if let Ok((_, _, target, _, _)) = sources.get(parent.parent())
            && target.is_some_and(|target| vmux_ecs::EntityTargetOps(*target).entity() == entity)
        {
            commands
                .entity(parent.parent())
                .insert(CatalogCapability::Failed)
                .remove::<EntityTarget<CatalogRead>>();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_timeout_rearms_early_drop_and_fails_on_fake_clock() {
        let mut app = App::new();
        app.add_plugins(CatalogPlugin);
        let clock = Clock::fake(0);
        app.insert_resource(clock.clone());
        app.world_mut()
            .spawn((ServiceConnected, SessionManagerView, PageReady));
        let source = app
            .world_mut()
            .spawn((
                CatalogSource,
                CatalogOrigin::Acp,
                CatalogCapability::Pending,
                CatalogGeneration(1),
                AgentId("codex".into()),
            ))
            .id();
        let operation = app
            .world_mut()
            .spawn((
                ChildOf(source),
                AcpCatalogRead,
                CatalogRead {
                    generation: 1,
                    wire_id: 42,
                },
                vmux_ecs::OperationState::Pending,
                CatalogQueued(vmux_api::protocol::ClientMessage::CancelAcpSessionCatalog {
                    request_id: 42,
                }),
            ))
            .id();
        app.world_mut()
            .entity_mut(source)
            .insert(EntityTarget::<CatalogRead>::new(operation));

        app.update();
        assert_eq!(
            app.world().get::<vmux_ecs::OperationState>(operation),
            Some(&vmux_ecs::OperationState::Running)
        );
        assert!(
            app.world()
                .get::<Deadline<CatalogTimeout>>(operation)
                .is_some()
        );

        vmux_ecs::time::ClockOps(&clock).advance(Duration::from_secs(10));
        app.world_mut()
            .entity_mut(operation)
            .remove::<Deadline<CatalogTimeout>>();
        app.update();
        assert_eq!(
            app.world().get::<vmux_ecs::OperationState>(operation),
            Some(&vmux_ecs::OperationState::Running)
        );
        assert!(
            app.world()
                .get::<Deadline<CatalogTimeout>>(operation)
                .is_some()
        );

        vmux_ecs::time::ClockOps(&clock).advance(CATALOG_REQUEST_TIMEOUT);
        app.update();
        assert_eq!(
            app.world().get::<vmux_ecs::OperationState>(operation),
            Some(&vmux_ecs::OperationState::Failed)
        );
        assert_eq!(
            app.world().get::<CatalogCapability>(source),
            Some(&CatalogCapability::Failed)
        );
    }
}
