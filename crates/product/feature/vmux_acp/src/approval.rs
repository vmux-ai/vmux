use bevy_app::{App, Plugin as BevyPlugin, PreStartup, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::ScheduleLabel;
use std::path::{Path, PathBuf};
use std::result::Result;
use vmux_contract::session::{AgentId, Session};
use vmux_ecs::{
    Active, BaseRevision, Cwd, OperationBundle, OperationError, OperationState, Revision,
};

pub use self::grants::Grants;
#[cfg(any(test, feature = "host"))]
pub(crate) use self::grants::Records;

#[cfg(feature = "host")]
pub(crate) mod codec;
mod grants;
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
            .add_systems(
                Reconcile,
                (initialize, remember, receive, materialize, receive_saves).chain(),
            )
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
                counts
                    .after(Resolve)
                    .in_set(vmux_ecs::SessionSet::ApprovalProjection),
            )
            .add_observer(remove)
            .init_schedule(Reconcile);
    }
}

#[derive(ScheduleLabel, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Reconcile;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Prepare;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Resolve;

fn spawn_default_file(mut commands: Commands) {
    commands.spawn(File::bundle(None));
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

impl File {
    fn bundle(path: Option<PathBuf>) -> impl Bundle {
        (
            Name::new("Agent approvals"),
            Active,
            Revision(0),
            BaseRevision(0),
            Self {
                loaded: path.is_none(),
                path,
                read: None,
                write: None,
                read_failed: false,
                write_failed: false,
                fingerprint: None,
            },
        )
    }
}

#[derive(Component)]
pub(crate) struct Agent;

#[derive(Component)]
pub(crate) struct Scope {
    session: Option<Entity>,
}

pub(crate) struct ScopeKey<'a>(pub(crate) &'a Path);

impl ScopeKey<'_> {
    pub(crate) fn value(&self) -> String {
        self.0.to_string_lossy().into_owned()
    }
}

#[derive(Component)]
pub struct Grant;

pub struct GrantKey<'a>(pub &'a str);

impl GrantKey<'_> {
    pub fn value(&self) -> String {
        let mut key = String::new();
        for part in self.0.trim().to_ascii_lowercase().split(|character: char| {
            character.is_ascii_whitespace() || matches!(character, '-' | '.' | ':' | '_')
        }) {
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
            commands.spawn(File::bundle(Some(request.0.clone())));
        }
    }
}

fn remember(
    mut requests: PopulatedMessageReader<Remember>,
    mut files: Query<&mut File>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let key = GrantKey(&request.tool).value();
        if key.is_empty() || request.agent.0.trim().is_empty() {
            continue;
        }
        let Ok(mut file) = files.get_mut(request.file) else {
            continue;
        };
        file.read_failed = false;
        file.write_failed = false;
        commands.spawn((
            OperationBundle::try_new("approval.remember")
                .unwrap()
                .running(),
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
    grants: Grants,
    sessions: Query<(Entity, &AgentId, &Cwd, Option<&Binding>, Option<&Pending>), With<Session>>,
    requests: Query<(&PendingScope, &AgentId, &Cwd)>,
    mut commands: Commands,
) {
    let Some(file) = grants.active() else {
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
                OperationBundle::try_new("approval.scope")
                    .unwrap()
                    .running(),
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
            commands
                .entity(entity)
                .insert(OperationError::new("approval initial read was canceled").unwrap());
        }
        if let Some(operation) = file.write {
            if operations.get(operation).is_ok_and(|state| {
                matches!(state, OperationState::Pending | OperationState::Running)
            }) {
                continue;
            }
            file.write = None;
            file.write_failed = true;
            commands
                .entity(entity)
                .insert(OperationError::new("approval replacement write was canceled").unwrap());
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

fn counts(
    grants: Grants,
    sessions: Populated<(Entity, Option<&vmux_contract::session::ApprovalCount>), With<Session>>,
    mut commands: Commands,
) {
    for (session, previous) in &sessions {
        let count = grants.count(session);
        if previous.is_none_or(|previous| previous.0 != count) {
            commands
                .entity(session)
                .insert(vmux_contract::session::ApprovalCount(count));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::system::RunSystemOnce;
    use vmux_ecs::EntityTarget;
    use vmux_ecs::time::TimePlugin;

    struct Fixture {
        app: App,
        file: Entity,
    }

    impl Fixture {
        fn new() -> Self {
            let mut app = App::new();
            app.add_plugins((TimePlugin, vmux_ecs::OperationPlugin, ApprovalPlugin));
            app.update();
            let file = app
                .world_mut()
                .query_filtered::<Entity, With<File>>()
                .single(app.world())
                .unwrap();
            Self { app, file }
        }

        fn session(&mut self, agent: &str, cwd: &str) -> Entity {
            let session = self
                .app
                .world_mut()
                .spawn((Session, AgentId(agent.into()), Cwd(cwd.into())))
                .id();
            self.app.update();
            session
        }

        fn remember(&mut self, session: Entity, tool: &str) {
            let agent = self.app.world().get::<AgentId>(session).unwrap().clone();
            let cwd = self.app.world().get::<Cwd>(session).unwrap().clone();
            self.app.world_mut().write_message(Remember {
                file: self.file,
                session,
                agent,
                cwd,
                tool: tool.into(),
            });
            self.app.update();
        }

        fn resolve(&mut self, session: Entity, repository: Option<&str>, directory: Option<&str>) {
            let operations: Vec<_> = self
                .app
                .world_mut()
                .query::<(Entity, &PendingScope)>()
                .iter(self.app.world())
                .filter(|(_, request)| request.session == session)
                .map(|(entity, _)| entity)
                .collect();
            for operation in operations {
                self.app.world_mut().write_message(Scoped {
                    operation,
                    repository: repository.map(PathBuf::from),
                    directory: directory.map(PathBuf::from),
                });
            }
            self.app.update();
        }

        fn allows(&mut self, session: Entity, tool: &str) -> bool {
            let tool = tool.to_string();
            self.app
                .world_mut()
                .run_system_once(move |grants: Grants| grants.allows(session, &tool))
                .unwrap()
        }

        fn count(&mut self) -> usize {
            self.app
                .world_mut()
                .query_filtered::<Entity, With<Grant>>()
                .iter(self.app.world())
                .count()
        }
    }

    #[test]
    fn requester_removal_between_receipt_validation_and_materialization_keeps_only_durable_grants()
    {
        for repository in [Some("/repo"), None] {
            let mut fixture = Fixture::new();
            let session = fixture.session("claude", "/repo/project");
            fixture.remember(session, "bash");
            fixture.app.add_systems(
                Update,
                (move |mut commands: Commands| {
                    commands.entity(session).try_despawn();
                })
                .after(receive)
                .before(materialize),
            );
            fixture.resolve(session, repository, None);
            assert!(fixture.app.world().get_entity(session).is_err());
            assert_eq!(fixture.count(), usize::from(repository.is_some()));
            let scopes: Vec<_> = fixture
                .app
                .world_mut()
                .query::<&Scope>()
                .iter(fixture.app.world())
                .map(|scope| scope.session)
                .collect();
            assert!(scopes.iter().all(Option::is_none));
            if repository.is_some() {
                let survivor = fixture.session("claude", "/repo/other");
                fixture.resolve(survivor, repository, None);
                assert!(fixture.allows(survivor, "bash"));
            }
        }
    }

    #[test]
    fn consent_receipt_cannot_retire_a_later_scope_receipt_in_the_same_batch() {
        let mut fixture = Fixture::new();
        let session = fixture.session("claude", "/repo/project");
        let pending = fixture.app.world().get::<Pending>(session).unwrap().0;
        fixture.remember(session, "bash");
        let consent = fixture
            .app
            .world_mut()
            .query::<(Entity, &PendingScope)>()
            .iter(fixture.app.world())
            .find_map(|(entity, request)| {
                (request.consent && request.session == session).then_some(entity)
            })
            .unwrap();
        for (operation, directory) in [(consent, "/repo/consented"), (pending, "/repo/current")] {
            fixture.app.world_mut().write_message(Scoped {
                operation,
                repository: Some(directory.into()),
                directory: None,
            });
        }
        fixture.app.update();
        assert_eq!(
            fixture.app.world().get::<OperationState>(pending),
            Some(&OperationState::Succeeded)
        );
        assert_eq!(
            fixture.app.world().get::<OperationState>(consent),
            Some(&OperationState::Succeeded)
        );
        assert!(!fixture.allows(session, "bash"));
        let matching = fixture.session("claude", "/repo/consented/subdir");
        fixture.resolve(matching, Some("/repo/consented"), None);
        assert!(fixture.allows(matching, "bash"));
    }

    #[test]
    fn save_acknowledgment_preserves_grants_created_after_its_captured_revision() {
        let mut fixture = Fixture::new();
        let session = fixture.session("claude", "/repo/project");
        fixture.resolve(session, Some("/repo"), None);
        fixture.remember(session, "bash");
        fixture.resolve(session, Some("/repo"), None);
        let revision = fixture.app.world().get::<Revision>(fixture.file).unwrap().0;
        let operation = fixture
            .app
            .world_mut()
            .spawn((
                OperationBundle::try_new("approval.write")
                    .unwrap()
                    .running(),
                EntityTarget::<File>::new(fixture.file),
                BaseRevision(revision),
            ))
            .id();
        fixture
            .app
            .world_mut()
            .get_mut::<File>(fixture.file)
            .unwrap()
            .write = Some(operation);
        fixture.remember(session, "read");
        fixture.resolve(session, Some("/repo"), None);
        fixture.app.world_mut().write_message(Saved {
            file: fixture.file,
            operation,
            revision,
            fingerprint: Some(7),
            result: Ok(()),
        });
        fixture.app.world_mut().run_schedule(Reconcile);
        assert!(fixture.allows(session, "bash"));
        assert!(fixture.allows(session, "read"));
        let rules: Vec<_> = fixture
            .app
            .world_mut()
            .query_filtered::<(&Name, Has<Explicit>), With<Grant>>()
            .iter(fixture.app.world())
            .map(|(name, explicit)| (name.as_str().to_string(), explicit))
            .collect();
        assert_eq!(rules.len(), 2);
        assert!(rules.contains(&("bash".into(), false)));
        assert!(rules.contains(&("read".into(), true)));
        assert_eq!(
            fixture
                .app
                .world()
                .get::<BaseRevision>(fixture.file)
                .unwrap()
                .0,
            revision
        );
    }

    #[test]
    fn shared_repository_grants_keep_agent_aliases_and_other_scopes_isolated() {
        let mut fixture = Fixture::new();
        let first = fixture.session("codex-acp", "/project-a");
        fixture.remember(first, "mcp__vmux__run");
        fixture.resolve(first, Some("/repository-a"), Some("/project-a"));
        let sibling = fixture.session("CODEX-ACP", "/project-b");
        fixture.resolve(sibling, Some("/repository-a"), Some("/project-b"));
        let alias = fixture.session("codex", "/project-a");
        fixture.resolve(alias, Some("/repository-a"), Some("/project-a"));
        let other = fixture.session("codex-acp", "/project-c");
        fixture.resolve(other, Some("/repository-b"), Some("/project-c"));
        assert!(fixture.allows(first, "mcp.vmux.run"));
        assert!(fixture.allows(sibling, "mcp-vmux-run"));
        assert!(!fixture.allows(alias, "mcp.vmux.run"));
        assert!(!fixture.allows(other, "mcp.vmux.run"));
        assert!(!fixture.allows(first, "mcp.vmux.open_file"));
        assert_eq!(fixture.count(), 1);
    }

    #[test]
    fn accepted_permission_is_immediate_only_for_its_captured_session_context() {
        let mut fixture = Fixture::new();
        let session = fixture.session("one", "/project-a");
        let other = fixture.session("one", "/project-a");
        fixture.remember(session, "execute command");
        assert!(fixture.allows(session, "execute_command"));
        assert!(!fixture.allows(other, "execute_command"));
        fixture
            .app
            .world_mut()
            .entity_mut(session)
            .insert(AgentId("two".into()));
        assert!(!fixture.allows(session, "execute_command"));
        fixture.resolve(session, Some("/repository-a"), Some("/project-a"));
        assert!(!fixture.allows(session, "execute_command"));
        fixture.resolve(other, Some("/repository-a"), Some("/project-a"));
        assert!(fixture.allows(other, "execute_command"));
    }

    #[test]
    fn accepted_grant_survives_requester_removal_and_coalesces_duplicates() {
        let mut fixture = Fixture::new();
        let session = fixture.session("one", "/project-a");
        fixture.remember(session, "edit");
        fixture.remember(session, "edit");
        fixture.app.world_mut().despawn(session);
        fixture.resolve(session, Some("/repository-a"), Some("/project-a"));
        let next = fixture.session("one", "/project-b");
        fixture.resolve(next, Some("/repository-a"), Some("/project-b"));
        assert!(fixture.allows(next, "edit"));
        assert_eq!(fixture.count(), 1);
    }

    #[test]
    fn unavailable_filesystem_scope_remains_transient_and_ends_with_its_session() {
        let mut fixture = Fixture::new();
        let session = fixture.session("one", "/missing");
        fixture.remember(session, "edit");
        fixture.resolve(session, None, None);
        let other = fixture.session("one", "/missing");
        fixture.resolve(other, None, None);
        assert!(fixture.allows(session, "edit"));
        assert!(!fixture.allows(other, "edit"));
        let file = fixture.file;
        let records = fixture
            .app
            .world_mut()
            .run_system_once(move |grants: Records| grants.records(file).len())
            .unwrap();
        assert_eq!(records, 0);
        fixture.app.world_mut().despawn(session);
        fixture.app.world_mut().flush();
        assert_eq!(fixture.count(), 0);
    }

    #[test]
    fn changing_directory_invalidates_the_binding_before_the_next_update() {
        let mut fixture = Fixture::new();
        let session = fixture.session("one", "/project-a");
        fixture.remember(session, "edit");
        fixture.resolve(session, None, Some("/project-a"));
        assert!(fixture.allows(session, "edit"));
        fixture
            .app
            .world_mut()
            .entity_mut(session)
            .insert(Cwd("/project-b".into()));
        assert!(!fixture.allows(session, "edit"));
        fixture.app.update();
        fixture.resolve(session, None, Some("/project-b"));
        assert!(!fixture.allows(session, "edit"));
    }
}
