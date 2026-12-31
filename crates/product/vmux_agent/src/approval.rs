use bevy_app::{App, Plugin as BevyPlugin, PreStartup, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::ScheduleLabel;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::result::Result;
use vmux_contract::session::{AgentId, ApprovalCount, Session};
use vmux_ecs::{
    Active, BaseRevision, Cwd, OperationBundle, OperationError, OperationState, Revision,
};

#[cfg(feature = "host")]
pub(crate) mod codec;
#[cfg(feature = "host")]
pub(crate) mod jobs;
mod receipts;
#[cfg(feature = "host")]
pub(crate) mod sync;

pub struct ApprovalPlugin;

impl BevyPlugin for ApprovalPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(receipts::ReceiptPlugin)
            .add_message::<StoreRequested>()
            .add_message::<Remember>()
            .add_message::<Scoped>()
            .add_message::<Loaded>()
            .add_message::<Saved>()
            .add_message::<PreparedGrant>()
            .add_systems(PreStartup, spawn_default_file)
            .configure_sets(Reconcile, (Prepare, Resolve).chain())
            .add_systems(Reconcile, (initialize, remember).chain().in_set(Prepare))
            .add_systems(
                Reconcile,
                (receive, materialize, receive_saves)
                    .chain()
                    .in_set(Resolve),
            )
            .add_systems(Reconcile, sync_session_grants.after(Resolve))
            .configure_sets(Update, (Prepare, Resolve).chain())
            .add_systems(
                Update,
                (initialize, remember, prepare).chain().in_set(Prepare),
            )
            .add_systems(
                Update,
                (receive, materialize, receive_saves, settle)
                    .chain()
                    .in_set(Resolve),
            )
            .add_systems(
                Update,
                sync_session_grants
                    .after(Resolve)
                    .in_set(vmux_ecs::SessionSet::ApprovalProjection),
            )
            .add_observer(remove)
            .init_schedule(Reconcile);
    }
}

#[derive(Component, Clone, Default, PartialEq, Eq)]
pub(crate) struct SessionGrantKeys {
    pub(crate) file: Option<Entity>,
    pub(crate) agent: String,
    pub(crate) cwd: PathBuf,
    pub(crate) keys: BTreeSet<String>,
}

#[derive(ScheduleLabel, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Reconcile;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Prepare;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Resolve;

fn spawn_default_file(mut commands: Commands) {
    commands.spawn((
        Name::new("Agent approvals"),
        Active,
        Revision(0),
        BaseRevision(0),
        File {
            loaded: true,
            path: None,
            read: None,
            write: None,
            read_failed: false,
            write_failed: false,
            fingerprint: None,
        },
    ));
}

#[derive(Component)]
pub(crate) struct File {
    pub(crate) path: Option<PathBuf>,
    pub(crate) loaded: bool,
    pub(crate) read: Option<Entity>,
    pub(crate) write: Option<Entity>,
    pub(crate) read_failed: bool,
    pub(crate) write_failed: bool,
    pub(crate) fingerprint: Option<u64>,
}

#[derive(Component)]
pub(crate) struct Agent;

#[derive(Component)]
pub(crate) struct Scope {
    session: Option<Entity>,
}

pub(crate) struct ScopeKey<'a>(pub(crate) &'a Path);

impl From<ScopeKey<'_>> for String {
    fn from(scope: ScopeKey<'_>) -> Self {
        scope.0.to_string_lossy().into_owned()
    }
}

#[derive(Component)]
pub struct Grant;

pub struct GrantKey<'a>(pub &'a str);

impl From<GrantKey<'_>> for String {
    fn from(grant: GrantKey<'_>) -> Self {
        let mut key = String::new();
        for part in grant
            .0
            .trim()
            .to_ascii_lowercase()
            .split(|character: char| {
                character.is_ascii_whitespace() || matches!(character, '-' | '.' | ':' | '_')
            })
        {
            if part.is_empty() {
                continue;
            }
            if !key.is_empty() {
                key.push('_');
            }
            key.push_str(part);
        }
        key
    }
}

#[derive(Component)]
pub(crate) struct Explicit;

#[derive(Component)]
pub(crate) struct Binding {
    scope: Entity,
    file: Entity,
    agent: String,
    cwd: PathBuf,
}

#[derive(Component)]
#[component(storage = "SparseSet")]
struct Pending(Entity);

#[derive(Component, Clone, Copy)]
#[component(storage = "SparseSet")]
pub struct PendingScope {
    pub file: Entity,
    pub session: Entity,
    pub consent: bool,
}

#[derive(Message)]
pub struct StoreRequested(pub PathBuf);

#[derive(Message)]
pub struct Remember {
    pub file: Entity,
    pub session: Entity,
    pub agent: AgentId,
    pub cwd: Cwd,
    pub tool: String,
}

#[derive(Message, Event)]
pub struct Scoped {
    pub operation: Entity,
    pub repository: Option<PathBuf>,
    pub directory: Option<PathBuf>,
}

#[derive(Message, Event)]
pub(crate) struct Loaded {
    pub(crate) file: Entity,
    pub(crate) operation: Entity,
    pub(crate) fingerprint: Option<u64>,
    pub(crate) result: Result<Vec<(String, String, String)>, String>,
}

#[derive(Message, Event)]
pub(crate) struct Saved {
    pub(crate) file: Entity,
    pub(crate) operation: Entity,
    pub(crate) revision: u64,
    pub(crate) fingerprint: Option<u64>,
    pub(crate) result: Result<(), String>,
}

fn initialize(
    mut requests: PopulatedMessageReader<StoreRequested>,
    mut files: Query<(Entity, &File)>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let mut selected = None;
        for (entity, file) in &mut files {
            commands.entity(entity).remove::<Active>();
            if file.path.as_ref() == Some(&request.0) {
                selected = Some(entity);
            }
        }
        if let Some(file) = selected {
            commands.entity(file).insert(Active);
        } else {
            commands.spawn((
                Name::new("Agent approvals"),
                Active,
                Revision(0),
                BaseRevision(0),
                File {
                    loaded: false,
                    path: Some(request.0.clone()),
                    read: None,
                    write: None,
                    read_failed: false,
                    write_failed: false,
                    fingerprint: None,
                },
            ));
        }
    }
}

fn remember(
    mut requests: PopulatedMessageReader<Remember>,
    mut files: Query<&mut File>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let key = String::from(GrantKey(&request.tool));
        if key.is_empty() || request.agent.0.trim().is_empty() {
            continue;
        }
        let Ok(mut file) = files.get_mut(request.file) else {
            continue;
        };
        file.read_failed = false;
        file.write_failed = false;
        commands.spawn((
            OperationBundle::named("approval.remember").running(),
            PendingScope {
                file: request.file,
                session: request.session,
                consent: true,
            },
            request.agent.clone(),
            request.cwd.clone(),
            Name::new(key),
            ChildOf(request.file),
        ));
    }
}

fn prepare(
    files: Query<Entity, (With<File>, With<Active>)>,
    sessions: Query<(Entity, &AgentId, &Cwd, Option<&Binding>, Option<&Pending>), With<Session>>,
    requests: Query<(&PendingScope, &AgentId, &Cwd)>,
    mut commands: Commands,
) {
    let Some(file) = files.iter().next() else {
        return;
    };
    for (session, agent, cwd, binding, pending) in &sessions {
        if binding.is_some_and(|binding| {
            binding.file == file && binding.agent == agent.0 && binding.cwd == cwd.0
        }) {
            continue;
        }
        commands.entity(session).remove::<Binding>();
        if let Some(pending) = pending {
            if requests
                .get(pending.0)
                .is_ok_and(|(request, actor, directory)| {
                    request.file == file && actor == agent && directory == cwd
                })
            {
                continue;
            }
            commands.entity(pending.0).try_despawn();
        }
        let operation = commands
            .spawn((
                OperationBundle::named("approval.scope").running(),
                PendingScope {
                    file,
                    session,
                    consent: false,
                },
                agent.clone(),
                cwd.clone(),
                Name::new("Approval scope"),
                ChildOf(session),
            ))
            .id();
        commands.entity(session).insert(Pending(operation));
    }
}

#[derive(Message, Event)]
struct PreparedGrant {
    file: Entity,
    actor: String,
    directory: String,
    transient: Option<Entity>,
    tool: Option<String>,
    binding: Option<(Entity, String, PathBuf)>,
    explicit: bool,
}

fn receive(
    mut loaded: ResMut<Messages<Loaded>>,
    mut scoped: ResMut<Messages<Scoped>>,
    mut commands: Commands,
) {
    for receipt in loaded.drain() {
        commands.trigger(receipt);
    }
    for receipt in scoped.drain() {
        commands.trigger(receipt);
    }
}

fn materialize(mut prepared: ResMut<Messages<PreparedGrant>>, mut commands: Commands) {
    for grant in prepared.drain() {
        commands.queue(move |world: &mut World| {
            world.trigger(grant);
            world.flush();
        });
    }
}

fn receive_saves(mut saved: ResMut<Messages<Saved>>, mut commands: Commands) {
    for receipt in saved.drain() {
        commands.trigger(receipt);
    }
}

fn settle(
    mut files: Populated<(Entity, &mut File)>,
    operations: Query<&OperationState>,
    mut commands: Commands,
) {
    for (entity, mut file) in &mut files {
        if let Some(operation) = file.read {
            if operations.get(operation).is_ok_and(|state| {
                matches!(state, OperationState::Pending | OperationState::Running)
            }) {
                continue;
            }
            file.read = None;
            file.loaded = false;
            file.read_failed = true;
            commands.entity(entity).insert(OperationError(
                "approval initial read was canceled".to_string(),
            ));
        }
        if let Some(operation) = file.write {
            if operations.get(operation).is_ok_and(|state| {
                matches!(state, OperationState::Pending | OperationState::Running)
            }) {
                continue;
            }
            file.write = None;
            file.write_failed = true;
            commands.entity(entity).insert(OperationError(
                "approval replacement write was canceled".to_string(),
            ));
        }
    }
}

fn remove(event: On<Remove<Session>>, scopes: Query<(Entity, &Scope)>, mut commands: Commands) {
    for (entity, scope) in &scopes {
        if scope.session == Some(event.entity) {
            commands.entity(entity).despawn();
        }
    }
}

fn sync_session_grants(
    files: Query<(Entity, &File), With<Active>>,
    agents: Query<(&ChildOf, &AgentId), With<Agent>>,
    scopes: Query<(&ChildOf, &Scope)>,
    rules: Query<(&ChildOf, &Name, Has<Explicit>), With<Grant>>,
    requests: Query<(&PendingScope, &AgentId, &Cwd, &Name, &OperationState)>,
    sessions: Populated<
        (
            Entity,
            &AgentId,
            &Cwd,
            Option<&Binding>,
            Option<&SessionGrantKeys>,
            Option<&ApprovalCount>,
        ),
        With<Session>,
    >,
    mut commands: Commands,
) {
    let active_file = files.iter().next();
    for (session, agent, cwd, binding, previous_keys, previous_count) in &sessions {
        let mut keys = BTreeSet::new();
        if !agent.0.trim().is_empty()
            && let Some((file, store)) = active_file
        {
            for (request, actor, directory, name, state) in &requests {
                if request.consent
                    && request.file == file
                    && request.session == session
                    && actor == agent
                    && directory == cwd
                    && !matches!(state, OperationState::Failed | OperationState::Canceled)
                {
                    keys.insert(name.as_str().to_string());
                }
            }
            if let Some(binding) = binding
                && binding.file == file
                && binding.agent == agent.0
                && binding.cwd == cwd.0
                && let Ok((parent, scope)) = scopes.get(binding.scope)
                && !scope.session.is_some_and(|owner| owner != session)
                && let Ok((root, actor)) = agents.get(parent.parent())
                && root.parent() == file
                && actor.0 == agent.0.trim().to_ascii_lowercase()
            {
                for (parent, name, explicit) in &rules {
                    if parent.parent() == binding.scope
                        && (store.loaded || explicit || scope.session.is_some())
                    {
                        keys.insert(name.as_str().to_string());
                    }
                }
            }
        }
        let count = u32::try_from(keys.len()).unwrap_or(u32::MAX);
        let next_keys = SessionGrantKeys {
            file: active_file.map(|(entity, _)| entity),
            agent: agent.0.clone(),
            cwd: cwd.0.clone(),
            keys,
        };
        if previous_keys != Some(&next_keys) {
            commands.entity(session).insert(next_keys);
        }
        if previous_count.is_none_or(|previous| previous.0 != count) {
            commands.entity(session).insert(ApprovalCount(count));
        }
    }
}

#[cfg(test)]
mod tests;
