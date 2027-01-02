use bevy_asset::{AssetPlugin, AssetServer};
use bevy_reflect::prelude::*;
use bevy_window::Window;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use bevy_window::PrimaryWindow;
use bevy_world_serialization::serde::WorldDeserializer;
use serde::de::DeserializeSeed;
use serde::ser;
use vmux_contract::layout::window::WindowHost;
use vmux_contract::store::{
    WorkspaceCommitCompleted, WorkspaceCommitRequest, WorkspaceStoredPlugin,
};
use vmux_ecs::time::{Clock, ClockAdvanced};
use vmux_ecs::{OperationBundle, OperationState};
use vmux_profile::{Paths, Profile, ProfileDirectories};
use vmux_store::State;
use vmux_test::{Driver, TempDir};

use super::super::persistence::{OrphanWrite, WriteCompleted};
use super::super::*;
use super::SerializationGate;

#[derive(Component, Clone, Debug, Default, Reflect)]
#[reflect(Component)]
#[require(Save)]
struct CommitValue {
    text: String,
}

#[derive(Component, Clone, Reflect)]
#[reflect(opaque)]
#[reflect(Component, Serialize, Deserialize)]
#[require(Save)]
struct CommitGateValue(Arc<SerializationGate>);

impl serde::Serialize for CommitGateValue {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if !self.0.enter() {
            return Err(ser::Error::custom("Workspace serialization did not drain"));
        }
        serializer.serialize_u32(1)
    }
}

impl<'de> serde::Deserialize<'de> for CommitGateValue {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let _ = <u32 as serde::Deserialize>::deserialize(deserializer)?;
        Ok(Self(Arc::new(SerializationGate::default())))
    }
}

#[derive(Resource, Default)]
struct CommitReplies(Vec<WorkspaceCommitCompleted>);

impl CommitReplies {
    fn record(mut requests: MessageReader<WorkspaceCommitCompleted>, mut replies: ResMut<Self>) {
        for request in requests.read() {
            replies.0.push(request.clone());
        }
    }
}

struct CommitFixture {
    app: App,
    clock: Clock,
    profile: Entity,
    store: Entity,
    requester: Entity,
    value: Entity,
    path: PathBuf,
    _directory: TempDir,
}

impl CommitFixture {
    fn new() -> Self {
        let directory = TempDir::new("vmux-space-commit").unwrap();
        let profile = Profile::from("workspace-commit-fixture");
        let paths = Paths::from((profile.clone(), directory.path().to_path_buf()));
        let mut app = App::new();
        let clock = Driver(&mut app).init_harness(1_700_000_000_000);
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            AssetPlugin::default(),
            WorkspaceStoredPlugin::<Space>::default(),
            WorkspaceStoredPlugin::<CommitValue>::default(),
            WorkspaceStoredPlugin::<CommitGateValue>::default(),
        ))
        .init_resource::<CommitReplies>()
        .add_systems(Last, CommitReplies::record)
        .add_plugins(WorkspaceStorePlugin);
        let profile = app
            .world_mut()
            .spawn((
                ActiveProfile(profile),
                Name::new("Workspace commit fixture profile"),
                ProfileDirectories(paths),
            ))
            .id();
        let requester = app
            .world_mut()
            .spawn(
                OperationBundle::try_new("fixture.commit")
                    .unwrap()
                    .running(),
            )
            .id();
        app.world_mut().spawn((Save, Space, Name::new("Workspace")));
        let value = app
            .world_mut()
            .spawn(CommitValue {
                text: "before".into(),
            })
            .id();
        app.update();
        let store = app
            .world_mut()
            .query_filtered::<Entity, With<AutoSave<WorkspaceStore>>>()
            .single(app.world())
            .unwrap();
        let path = app.world().get::<FilePath>(store).unwrap().0.clone();
        assert!(path.starts_with(directory.path()));
        assert!(!path.exists());
        Self {
            app,
            clock,
            profile,
            store,
            requester,
            value,
            path,
            _directory: directory,
        }
    }

    fn request(&mut self) -> WorkspaceCommitRequest {
        let request = WorkspaceCommitRequest {
            request_id: Uuid(uuid::Uuid::new_v4().to_string()),
            requester: self.requester,
            profile: self.profile,
            path: self.path.clone(),
            required: self.value,
        };
        self.app.world_mut().write_message(request.clone());
        request
    }

    fn reply(&self, request: &WorkspaceCommitRequest) -> Option<&WorkspaceCommitCompleted> {
        self.app
            .world()
            .resource::<CommitReplies>()
            .0
            .iter()
            .find(|reply| reply.request_id == request.request_id)
    }

    fn finish(&mut self, request: &WorkspaceCommitRequest) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while self.reply(request).is_none() {
            assert!(Instant::now() < deadline, "Workspace commit did not settle");
            self.app.update();
            thread::sleep(Duration::from_millis(1));
        }
    }

    fn restored(&self) -> String {
        let registry = self.app.world().resource::<AppTypeRegistry>().clone();
        let registry = registry.read();
        let mut assets = self.app.world().resource::<AssetServer>().clone();
        let bytes = fs::read(&self.path).unwrap();
        let mut deserializer = ron::Deserializer::from_bytes(&bytes).unwrap();
        let saved = WorldDeserializer {
            type_registry: &registry,
            load_from_path: &mut assets,
        }
        .deserialize(&mut deserializer)
        .unwrap();
        let mut world = World::new();
        saved
            .write_to_world_with(&mut world, &mut Default::default(), &registry)
            .unwrap();
        world
            .query::<&CommitValue>()
            .single(&world)
            .unwrap()
            .text
            .clone()
    }

    fn block(&mut self) -> Arc<SerializationGate> {
        let gate = Arc::new(SerializationGate::default());
        self.app.world_mut().spawn(CommitGateValue(gate.clone()));
        gate
    }

    fn advance_time(&mut self) {
        let _ = ClockAdvanced::from((&*self.clock, Duration::from_secs(61)));
    }
}

#[test]
fn workspace_commit_correlates_native_success_and_restored_data() {
    let mut fixture = CommitFixture::new();
    let request = fixture.request();
    fixture.finish(&request);
    let reply = fixture.reply(&request).unwrap();
    assert_eq!(
        (reply.requester, reply.profile, reply.store, &reply.path),
        (
            fixture.requester,
            fixture.profile,
            fixture.store,
            &fixture.path
        )
    );
    assert!(reply.result.is_ok());
    assert!(reply.revision > 0);
    assert_eq!(fixture.restored(), "before");
    fixture.app.world_mut().write_message(request.clone());
    fixture.app.update();
    assert_eq!(fixture.app.world().resource::<CommitReplies>().0.len(), 1);
}

#[test]
fn workspace_commit_coalesces_independent_waiters_into_one_snapshot() {
    let mut fixture = CommitFixture::new();
    let first = fixture.request();
    let second = fixture.request();
    fixture.finish(&second);
    assert!(fixture.reply(&first).unwrap().result.is_ok());
    assert_eq!(
        fixture.reply(&first).unwrap().revision,
        fixture.reply(&second).unwrap().revision
    );
    assert_eq!(fixture.restored(), "before");
}

#[test]
fn workspace_commit_refuses_required_data_excluded_from_the_actual_capture() {
    let mut fixture = CommitFixture::new();
    fixture
        .app
        .world_mut()
        .spawn((Window::default(), PrimaryWindow));
    let secondary = fixture.app.world_mut().spawn(Window::default()).id();
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.value)
        .insert(WindowHost(secondary));
    let request = fixture.request();
    fixture.finish(&request);
    assert!(fixture.reply(&request).unwrap().result.is_err());
    assert!(!fixture.path.exists());
    assert!(
        fixture
            .app
            .world()
            .get::<PendingWrite>(fixture.store)
            .is_none()
    );
}

#[test]
fn workspace_commit_refuses_missing_or_omitted_required_data_without_io() {
    for kind in ["missing", "not-stored", "omitted", "unregistered"] {
        let mut fixture = CommitFixture::new();
        match kind {
            "missing" => {
                fixture.app.world_mut().despawn(fixture.value);
            }
            "not-stored" => {
                fixture
                    .app
                    .world_mut()
                    .entity_mut(fixture.value)
                    .remove::<Save>();
            }
            "omitted" => {
                let mut filter = fixture
                    .app
                    .world_mut()
                    .get_mut::<SnapshotFilter>(fixture.store)
                    .unwrap();
                filter.components = filter.components.clone().deny::<CommitValue>();
            }
            "unregistered" => {
                fixture.value = fixture
                    .app
                    .world_mut()
                    .spawn((Save, Name::new("No stored data")))
                    .id();
            }
            _ => unreachable!(),
        }
        let request = fixture.request();
        fixture.finish(&request);
        assert!(fixture.reply(&request).unwrap().result.is_err(), "{kind}");
        assert!(!fixture.path.exists(), "{kind}");
        assert!(
            fixture
                .app
                .world()
                .get::<PendingWrite>(fixture.store)
                .is_none()
        );
    }
}

#[test]
fn workspace_commit_rejects_wrong_source_and_cancellation_before_submit() {
    for kind in [
        "profile",
        "path",
        "requester",
        "canceled",
        "restore",
        "incomplete",
        "refused",
    ] {
        let mut fixture = CommitFixture::new();
        let mut request = WorkspaceCommitRequest {
            request_id: Uuid(uuid::Uuid::new_v4().to_string()),
            requester: fixture.requester,
            profile: fixture.profile,
            path: fixture.path.clone(),
            required: fixture.value,
        };
        match kind {
            "profile" => {
                request.profile = fixture.app.world_mut().spawn_empty().id();
            }
            "path" => {
                request.path = fixture.path.with_extension("other");
            }
            "requester" => {
                fixture.app.world_mut().despawn(fixture.requester);
            }
            "canceled" => {
                fixture
                    .app
                    .world_mut()
                    .entity_mut(fixture.requester)
                    .insert(OperationState::Canceled);
            }
            "restore" => {
                fixture
                    .app
                    .world_mut()
                    .get_mut::<State>(fixture.store)
                    .unwrap()
                    .phase = vmux_store::Phase::Resolve;
            }
            "incomplete" => {
                fixture
                    .app
                    .world_mut()
                    .get_mut::<WorkspaceRestore>(fixture.store)
                    .unwrap()
                    .complete = false;
            }
            "refused" => {
                fixture.app.insert_resource(WorkspaceLoadRefused);
            }
            _ => unreachable!(),
        }
        fixture.app.world_mut().write_message(request.clone());
        fixture.finish(&request);
        assert!(fixture.reply(&request).unwrap().result.is_err(), "{kind}");
        assert!(!fixture.path.exists(), "{kind}");
    }
}

#[test]
fn workspace_commit_an_older_native_receipt_cannot_complete_a_newer_request() {
    let mut fixture = CommitFixture::new();
    let gate = fixture.block();
    let first = fixture.request();
    fixture.app.update();
    gate.wait_started();
    fixture
        .app
        .world_mut()
        .get_mut::<CommitValue>(fixture.value)
        .unwrap()
        .text = "after".into();
    let second = fixture.request();
    fixture.app.update();
    assert!(fixture.reply(&second).is_none());
    gate.release();
    fixture.finish(&second);
    assert!(fixture.reply(&first).unwrap().revision < fixture.reply(&second).unwrap().revision);
    assert_eq!(fixture.restored(), "after");
}

#[test]
fn workspace_commit_requester_retirement_waits_for_submitted_io() {
    let mut fixture = CommitFixture::new();
    let gate = fixture.block();
    let request = fixture.request();
    fixture.app.update();
    gate.wait_started();
    fixture.app.world_mut().despawn(fixture.requester);
    fixture.app.update();
    assert!(fixture.reply(&request).is_none());
    assert!(
        fixture
            .app
            .world()
            .get::<PendingWrite>(fixture.store)
            .is_some()
    );
    gate.release();
    fixture.finish(&request);
    assert!(fixture.reply(&request).unwrap().result.is_err());
    assert_eq!(fixture.restored(), "before");
}

#[test]
fn workspace_commit_in_place_profile_replacement_refuses_stale_delivery_after_drain() {
    let mut fixture = CommitFixture::new();
    let gate = fixture.block();
    let request = fixture.request();
    fixture.app.update();
    gate.wait_started();
    let replacement = Paths::from((
        Profile::from("replacement"),
        fixture._directory.path().join("replacement"),
    ));
    let replacement_path =
        PathBuf::from(vmux_profile::StoreDirectory(&replacement)).join("store.ron");
    fixture.app.world_mut().entity_mut(fixture.profile).insert((
        ActiveProfile(Profile::from("replacement")),
        ProfileDirectories(replacement),
    ));
    fixture.app.update();
    assert!(fixture.reply(&request).is_none());
    gate.release();
    fixture.finish(&request);
    assert!(fixture.reply(&request).unwrap().result.is_err());
    assert_eq!(fixture.restored(), "before");
    assert!(!replacement_path.exists());
}

#[test]
fn workspace_commit_store_retirement_keeps_orphan_custody_and_original_path() {
    let mut fixture = CommitFixture::new();
    let gate = fixture.block();
    let request = fixture.request();
    fixture.app.update();
    gate.wait_started();
    fixture.app.world_mut().despawn(fixture.store);
    fixture.app.update();
    assert!(fixture.reply(&request).is_none());
    assert_eq!(
        fixture
            .app
            .world_mut()
            .query_filtered::<Entity, With<OrphanWrite>>()
            .iter(fixture.app.world())
            .count(),
        1
    );
    gate.release();
    fixture.finish(&request);
    assert!(fixture.reply(&request).unwrap().result.is_err());
    assert_eq!(fixture.reply(&request).unwrap().path, fixture.path);
    assert_eq!(fixture.restored(), "before");
    assert_eq!(
        fixture
            .app
            .world_mut()
            .query_filtered::<Entity, With<OrphanWrite>>()
            .iter(fixture.app.world())
            .count(),
        0
    );
}

#[test]
fn workspace_commit_partial_schema_failure_retries_the_same_identity() {
    let mut fixture = CommitFixture::new();
    let version = PathBuf::from(super::super::hydration::StoreFiles(&fixture.path));
    fs::create_dir_all(&version).unwrap();
    let request = fixture.request();
    fixture.app.update();
    let deadline = Instant::now() + Duration::from_secs(5);
    while fixture
        .app
        .world()
        .get::<State>(fixture.store)
        .unwrap()
        .error
        .as_deref()
        .is_none()
    {
        assert!(Instant::now() < deadline);
        fixture.app.update();
        thread::sleep(Duration::from_millis(1));
    }
    assert!(fixture.path.is_file());
    assert!(fixture.reply(&request).is_none());
    fs::remove_dir(version).unwrap();
    fixture.advance_time();
    fixture.finish(&request);
    assert!(fixture.reply(&request).unwrap().result.is_ok());
    assert_eq!(fixture.app.world().resource::<CommitReplies>().0.len(), 1);
    assert_eq!(fixture.restored(), "before");
}

#[test]
fn workspace_commit_a_receipt_from_a_failed_capture_cannot_complete_its_retry() {
    let mut fixture = CommitFixture::new();
    let version = PathBuf::from(super::super::hydration::StoreFiles(&fixture.path));
    fs::create_dir_all(&version).unwrap();
    let request = fixture.request();
    fixture.app.update();
    let pending = fixture
        .app
        .world()
        .get::<PendingWrite>(fixture.store)
        .unwrap();
    let capture = pending.capture.clone();
    let revision = pending.revision;
    let deadline = Instant::now() + Duration::from_secs(5);
    while fixture
        .app
        .world()
        .get::<State>(fixture.store)
        .unwrap()
        .error
        .as_deref()
        .is_none()
    {
        assert!(Instant::now() < deadline);
        fixture.app.update();
        thread::sleep(Duration::from_millis(1));
    }
    fs::remove_dir(version).unwrap();
    fixture.advance_time();
    fixture.app.update();
    fixture.app.world_mut().trigger(WriteCompleted {
        capture,
        target: EntityTarget::new(fixture.store),
        revision,
        path: fixture.path.clone(),
        result: Ok(()),
    });
    assert!(fixture.reply(&request).is_none());
    fixture.finish(&request);
    assert!(fixture.reply(&request).unwrap().result.is_ok());
    assert_eq!(fixture.restored(), "before");
}
