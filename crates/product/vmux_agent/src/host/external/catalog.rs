use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use crate::AgentSettings;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::protocol::{AcpProviderSession, ClientMessage};
use vmux_contract::layout::surface::SurfaceBlocked;
use vmux_contract::session::provider::{
    Capability as CatalogCapability, Discovery as CatalogDiscovery,
    Generation as CatalogGeneration, Origin as CatalogOrigin, Read as CatalogRead,
    Source as CatalogSource,
};
use vmux_contract::session::surface::{SessionManagerView, SessionView};
use vmux_contract::session::{AgentFamily, AgentId, ProviderSession, Route};
use vmux_ecs::page::PageReady;
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin};
use vmux_ecs::{EntityTarget, SessionSet};
use vmux_profile::ActiveProfileQuery;
use vmux_tool::InventoryChanged;
use vmux_transport::{ServiceConnected, ServiceMessagePlugin, ServiceRequest};

use super::text::Timestamp;
use crate::host::acp::AcpPackageChanged;
use crate::host::acp::installed::{Checked, InstalledAgent, InstalledSet};
use crate::host::acp::installed_launch;
use crate::host::acp::registry::RegistryAgent;

mod delivery;
mod prepare;

pub(super) struct CatalogTimeout;

pub(super) struct CatalogPlugin;

impl Plugin for CatalogPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            DeadlinePlugin::<CatalogTimeout>::default(),
            prepare::PreparePlugin,
            delivery::DeliveryPlugin,
        ))
        .add_message::<AcpPackageChanged>()
        .add_message::<InventoryChanged>()
        .add_message::<ServiceRequest>()
        .add_plugins(ServiceMessagePlugin::<AcpCatalogReceived>::default())
        .configure_sets(
            Update,
            (
                CatalogPhase::Register,
                CatalogPhase::Cancel,
                CatalogPhase::Begin,
                CatalogPhase::Configure.before(installed_launch::PreparationSet),
                CatalogPhase::Prepared.after(installed_launch::PreparationSet),
                CatalogPhase::Delivery,
            )
                .chain()
                .before(SessionSet::CatalogPrepared)
                .after(InstalledSet),
        )
        .add_systems(
            Update,
            (register, refresh, fail_unavailable)
                .chain()
                .in_set(CatalogPhase::Register),
        )
        .add_systems(
            Update,
            (mark_revoked, cancel).chain().in_set(CatalogPhase::Cancel),
        );
        app.world_mut()
            .spawn((CatalogControl::default(), CatalogDiscovery::default()));
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum CatalogPhase {
    Register,
    Cancel,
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
#[component(storage = "SparseSet")]
pub(super) struct CatalogQueued(pub(super) ClientMessage);

#[derive(Component)]
pub(super) struct CatalogBinding {
    pub(super) agent: Entity,
}

#[derive(Component)]
#[component(storage = "SparseSet")]
struct CatalogRevoked;

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(super) struct RetiringCatalog;

#[derive(Component)]
#[component(storage = "SparseSet")]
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

impl From<&AcpCatalogReceived> for Vec<ProviderSession> {
    fn from(received: &AcpCatalogReceived) -> Self {
        let mut sessions = received
            .sessions
            .iter()
            .filter(|session| !session.id.trim().is_empty())
            .map(|session| {
                let updated_at = i64::from(Timestamp(&session.updated_at));
                let name = if session.title.trim().is_empty() {
                    session.id.clone()
                } else {
                    session.title.clone()
                };
                ProviderSession {
                    kind: format!("acp:{}", received.agent_id),
                    sid: session.id.clone(),
                    agent: received.agent_id.clone(),
                    agent_name: received.agent_name.clone(),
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
        sessions.sort_by_key(|session| Reverse(session.updated_at));
        sessions
    }
}

fn register(
    agents: Query<&RegistryAgent, With<InstalledAgent>>,
    pending: Query<&RegistryAgent, Without<Checked>>,
    settings: Query<&AgentSettings>,
    sources: Query<(Entity, &AgentId, &CatalogOrigin, Option<&Name>), With<CatalogSource>>,
    mut state: Single<&mut CatalogControl>,
    mut commands: Commands,
) {
    let Some(settings) = settings.iter().next() else {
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
        installed_families.insert(AgentFamily::from(agent.id.as_str()));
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
    for config in &settings.acp {
        if config.command.trim().is_empty()
            || present.contains(config.id.as_str())
            || installed_families.contains(&AgentFamily::from(config.id.as_str()))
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
    manager_views: Query<(), (With<SessionManagerView>, With<PageReady>)>,
    provider_pages: Query<
        &vmux_ecs::PageMetadata,
        (
            With<SessionView>,
            With<PageReady>,
            With<vmux_ecs::KeyboardOwner>,
            Without<SurfaceBlocked>,
        ),
    >,
    connected: Query<Ref<ServiceConnected>>,
    agents: Query<(Ref<RegistryAgent>, Option<Ref<Checked>>)>,
    mut packages: MessageReader<AcpPackageChanged>,
    mut tools: MessageReader<InventoryChanged>,
    mut state: Single<&mut CatalogControl>,
) {
    let present = !manager_views.is_empty()
        || provider_pages.iter().any(|page| {
            matches!(
                Route::try_from(page.url.as_str()).ok(),
                Some(Route::Provider { .. })
            )
        });
    if present != state.active || !present {
        state.refresh = true;
    }
    state.active = present;
    let mut changed = packages.read().count() > 0;
    for change in tools.read() {
        changed |= change.0.0 == "acp";
    }
    changed |= agents.iter().any(|(agent, checked)| {
        agent.is_changed() || checked.is_some_and(|checked| checked.is_changed())
    });
    changed |= connected.iter().any(|connected| connected.is_added());
    state.refresh |= changed;
}

fn fail_unavailable(
    connected: Query<(), With<ServiceConnected>>,
    unavailable: Query<(), With<vmux_transport::ServiceUnavailable>>,
    mut state: Single<&mut CatalogControl>,
    sources: Query<(Entity, &CatalogOrigin, &CatalogCapability), With<CatalogSource>>,
    mut commands: Commands,
) {
    if !state.active || !connected.is_empty() || unavailable.is_empty() {
        return;
    }
    for (entity, origin, capability) in &sources {
        if *origin == CatalogOrigin::Acp && *capability != CatalogCapability::Failed {
            commands.entity(entity).insert(CatalogCapability::Failed);
        }
    }
    state.refresh = true;
}

fn mark_revoked(
    installed: Query<&Checked, With<InstalledAgent>>,
    profiles: Query<ActiveProfileQuery>,
    operations: Query<
        (Entity, &vmux_ecs::OperationState, &CatalogBinding, &Checked),
        (With<AcpCatalogRead>, Without<CatalogRevoked>),
    >,
    mut commands: Commands,
) {
    let active_profile = profiles.single().ok();
    for (entity, status, binding, source) in &operations {
        if !matches!(
            status,
            vmux_ecs::OperationState::Pending | vmux_ecs::OperationState::Running
        ) {
            continue;
        }
        let accepted = active_profile.as_ref().is_some_and(|profile| {
            profile.entity == source.profile
                && profile.directories.0.data.join("agents") == source.path
        }) && installed.get(binding.agent).ok() == Some(source);
        if !accepted {
            commands.entity(entity).insert(CatalogRevoked);
        }
    }
}

fn cancel(
    connected: Query<(), With<ServiceConnected>>,
    clock: Option<Res<Clock>>,
    mut state: Single<&mut CatalogControl>,
    mut requests: MessageWriter<ServiceRequest>,
    sources: Query<(Option<&EntityTarget<CatalogRead>>, Has<RetiringCatalog>), With<CatalogSource>>,
    operations: Query<
        (
            Entity,
            &ChildOf,
            &CatalogRead,
            &vmux_ecs::OperationState,
            Option<&CatalogStarted>,
            Has<CatalogRevoked>,
            Has<Deadline<CatalogTimeout>>,
        ),
        With<AcpCatalogRead>,
    >,
    mut commands: Commands,
) {
    let now = clock.as_deref().map_or_else(Instant::now, Instant::from);
    let online = !connected.is_empty();
    for (entity, parent, read, status, started, revoked, has_deadline) in &operations {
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
            .is_ok_and(|(_, retiring)| retiring);
        if state.active && online && !timeout && !retiring && !revoked {
            if let Some(elapsed) = elapsed
                && !has_deadline
                && let Some(clock) = clock.as_deref()
            {
                commands
                    .entity(entity)
                    .insert(Deadline::<CatalogTimeout>::from((
                        clock,
                        CATALOG_REQUEST_TIMEOUT.saturating_sub(elapsed),
                    )));
            }
            continue;
        }
        state.refresh |= retiring || revoked;
        if started.is_some() && online {
            requests.write(ServiceRequest(ClientMessage::CancelAcpSessionCatalog {
                request_id: read.wire_id,
            }));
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
        if let Ok((target, _)) = sources.get(parent.parent())
            && target.is_some_and(|target| Entity::from(*target) == entity)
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
    use vmux_ecs::time::{ClockAdvanced, TimePlugin};
    use vmux_session::provider::ProviderPlugin;

    use super::*;

    #[test]
    fn catalog_timeout_rearms_early_drop_and_fails_on_fake_clock() {
        let mut app = App::new();
        app.add_plugins((TimePlugin, ProviderPlugin, CatalogPlugin));
        let clock = Clock::from(0);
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
                CatalogQueued(ClientMessage::CancelAcpSessionCatalog { request_id: 42 }),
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

        let _ = ClockAdvanced::from((&*clock, Duration::from_secs(10)));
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

        let _ = ClockAdvanced::from((&*clock, CATALOG_REQUEST_TIMEOUT));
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
