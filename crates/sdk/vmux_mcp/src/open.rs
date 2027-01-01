use std::fs::File;
use std::io::{ErrorKind, Write};
use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::*;
use bevy_ecs::world::DeferredWorld;
use vmux_ecs::{
    JobWake, Operation, OperationBundle, OperationPolicy, OperationRetained, OperationState,
    OperationTarget, PageMetadata, PageOpenRequest, PageOpenTarget, UiEvent,
};
use vmux_job::{
    CancelToken, JobSet, Lane, WorkerRuntime, WorkerTaskFailed, WorkerTaskPlugin,
    WorkerTaskRunning, WorkerTaskSpawned,
};

use crate::presentation::State;
use crate::route::ToolRoute;
use crate::storage::{CreateDirectory, NewFile};
use vmux_tool::Store;
use vmux_tool::io::PathChanged;
use vmux_tool::state::OpenRequest;
use vmux_tool::tool_inventory::Registry;

pub(crate) struct ToolOpenPlugin;

impl Plugin for ToolOpenPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(WorkerTaskPlugin::<CreateEmptyFileOutcome>::default())
            .add_observer(accept)
            .add_systems(Update, cancel.in_set(vmux_tool::ToolOperationCancelSet))
            .add_systems(Update, submit_create_empty_file.in_set(JobSet::Submit))
            .add_systems(
                PostUpdate,
                cleanup_create_empty_file.in_set(JobSet::Cleanup),
            )
            .add_systems(PostUpdate, finish.after(JobSet::Cleanup));
    }
}

fn wake_request(world: DeferredWorld, _context: HookContext) {
    if let Some(wake) = world.get_resource::<JobWake>() {
        wake.0.wake_by_ref();
    }
}

#[derive(Component)]
struct Work {
    page: Entity,
    generation: u64,
    registry: Entity,
    store: Store,
    path: PathBuf,
}

fn accept(
    trigger: On<UiEvent<OpenRequest>>,
    pages: Query<(&State, &PageMetadata)>,
    store: Single<(Entity, &Store), With<Registry>>,
    mut requests: MessageWriter<PageOpenRequest>,
    mut commands: Commands,
) {
    let page = trigger.event_target();
    let Ok((state, metadata)) = pages.get(page) else {
        return;
    };
    if ToolRoute::try_from(metadata.url.as_str()).is_err() {
        return;
    }
    let (registry, store) = *store;
    if !state
        .source
        .as_ref()
        .is_some_and(|(source, captured)| *source == registry && captured == store)
    {
        return;
    }
    let path = PathBuf::from(trigger.event().payload.path.trim());
    let Ok(url) = url::Url::from_file_path(&path) else {
        return;
    };
    let mcp_config = path == store.paths.config_dir.join("mcp.ron");
    if path != store.paths.config_dir.join("tools/Brewfile") && !mcp_config {
        requests.write(PageOpenRequest {
            target: PageOpenTarget::NewStack,
            url: url.to_string(),
            request_id: None,
        });
        return;
    }
    let initial = if mcp_config {
        String::try_from(&crate::mcp_config::ConfigFile::default())
            .unwrap_or_default()
            .into_bytes()
    } else {
        Vec::new()
    };
    commands.spawn((
        OperationBundle::named("tool.file.open").running(),
        OperationRetained,
        Work {
            page,
            generation: state.generation,
            registry,
            store: store.clone(),
            path: path.clone(),
        },
        CreateEmptyFile { path, initial },
    ));
}

fn cancel(
    work: Query<(Entity, &Work)>,
    pages: Query<(&State, &PageMetadata)>,
    stores: Query<&Store, With<Registry>>,
    mut commands: Commands,
) {
    for (entity, work) in &work {
        let valid = pages.get(work.page).is_ok_and(|(state, metadata)| {
            state.generation == work.generation
                && state.source.as_ref().is_some_and(|(source, captured)| {
                    *source == work.registry && captured == &work.store
                })
                && ToolRoute::try_from(metadata.url.as_str()).is_ok()
        }) && stores.get(work.registry).ok() == Some(&work.store);
        if !valid {
            commands.entity(entity).insert(OperationState::Canceled);
        }
    }
}

fn finish(
    work: Query<(
        Entity,
        &Work,
        &OperationState,
        Option<&CreateEmptyFileOutcome>,
        Option<&WorkerTaskFailed<CreateEmptyFileOutcome>>,
        Has<CreateEmptyFile>,
    )>,
    captures: Query<&OperationTarget, With<vmux_job::Capture>>,
    pages: Query<(&State, &PageMetadata)>,
    stores: Query<&Store, With<Registry>>,
    mut requests: MessageWriter<PageOpenRequest>,
    mut commands: Commands,
) {
    for (entity, work, state, outcome, failed, requested) in &work {
        if requested || captures.iter().any(|target| target.entity() == entity) {
            continue;
        }
        let valid = pages.get(work.page).is_ok_and(|(state, metadata)| {
            state.generation == work.generation
                && state.source.as_ref().is_some_and(|(source, captured)| {
                    *source == work.registry && captured == &work.store
                })
                && ToolRoute::try_from(metadata.url.as_str()).is_ok()
        }) && stores.get(work.registry).ok() == Some(&work.store);
        if *state == OperationState::Running && valid {
            if outcome.is_none() && failed.is_none() {
                continue;
            }
            if let Some(CreateEmptyFileOutcome(Err(error))) = outcome {
                bevy_log::warn!("could not create managed Brewfile: {error}");
            } else if let Some(failed) = failed {
                bevy_log::warn!("could not create managed Brewfile: {}", failed.error);
            }
            if let Ok(url) = url::Url::from_file_path(&work.path) {
                requests.write(PageOpenRequest {
                    target: PageOpenTarget::NewStack,
                    url: url.to_string(),
                    request_id: None,
                });
            }
        }
        commands.entity(entity).despawn();
    }
}

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
struct CreateEmptyFile {
    path: PathBuf,
    initial: Vec<u8>,
}

#[derive(Component)]
struct CreateEmptyFileOutcome(Result<PathChanged, String>);

fn submit_create_empty_file(
    pending: Query<
        (
            Entity,
            &CreateEmptyFile,
            &OperationState,
            Option<&OperationPolicy>,
            Has<vmux_ecs::OperationAdmitted>,
        ),
        (
            With<Operation>,
            Without<WorkerTaskRunning<CreateEmptyFileOutcome>>,
        ),
    >,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, state, policy, admitted) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<CreateEmptyFile>();
            continue;
        }
        if policy == Some(&OperationPolicy::SerializePerTarget) && !admitted {
            continue;
        }
        let job = job.clone();
        if WorkerTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |cancel: CancelToken| {
                let result = (|| {
                    if bool::from(&cancel) {
                        return Err("file creation canceled".into());
                    }
                    if !job.path.is_absolute() {
                        return Err("file creation requires an absolute path".into());
                    }
                    let parent = job.path.parent().ok_or("file path has no parent")?;
                    <()>::try_from(CreateDirectory(parent)).map_err(|error| error.to_string())?;
                    if bool::from(&cancel) {
                        return Err("file creation canceled".into());
                    }
                    match File::try_from(NewFile(&job.path)) {
                        Ok(mut file) => {
                            if !job.initial.is_empty() {
                                file.write_all(&job.initial)
                                    .map_err(|error| error.to_string())?;
                            }
                            Ok(PathChanged(true))
                        }
                        Err(error) if error.kind() == ErrorKind::AlreadyExists => {
                            Ok(PathChanged(false))
                        }
                        Err(error) => Err(error.to_string()),
                    }
                })();
                CreateEmptyFileOutcome(result)
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<CreateEmptyFile>()
                .try_insert(OperationState::Running);
        }
    }
}

fn cleanup_create_empty_file(
    requests: Query<(Entity, &OperationState), (With<Operation>, With<CreateEmptyFile>)>,
    mut commands: Commands,
) {
    for (entity, state) in &requests {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<CreateEmptyFile>();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::thread;
    use std::time::{Duration, Instant};

    use super::*;
    use crate::presentation::tests::Fixture;

    #[test]
    fn opening_the_managed_brewfile_creates_only_missing_files_and_preserves_foreign_contents() {
        let mut fixture = Fixture::new();
        let page = fixture.page("vmux://tools/homebrew");
        let path = fixture.store.paths.config_dir.join("tools/Brewfile");
        for existing in [false, true] {
            if existing {
                fs::write(&path, b"# existing native configuration\n").unwrap();
            }
            fixture.app.world_mut().trigger(UiEvent {
                page,
                payload: OpenRequest {
                    path: path.to_string_lossy().into_owned(),
                },
            });
            let deadline = Instant::now() + Duration::from_secs(5);
            let requests = loop {
                fixture.app.update();
                let requests: Vec<_> = fixture
                    .app
                    .world_mut()
                    .resource_mut::<Messages<PageOpenRequest>>()
                    .drain()
                    .collect();
                if !requests.is_empty() {
                    break requests;
                }
                assert!(
                    Instant::now() < deadline,
                    "native Brewfile open did not complete"
                );
                thread::sleep(Duration::from_millis(1));
            };
            assert_eq!(requests.len(), 1);
            assert_eq!(
                requests[0].url,
                url::Url::from_file_path(&path).unwrap().to_string()
            );
            assert_eq!(
                fs::read(&path).unwrap(),
                if existing {
                    b"# existing native configuration\n".as_slice()
                } else {
                    b"".as_slice()
                }
            );
            assert!(
                fixture
                    .app
                    .world_mut()
                    .query::<&Work>()
                    .iter(fixture.app.world())
                    .next()
                    .is_none()
            );
        }
    }

    #[test]
    fn retired_pages_and_replaced_stores_refuse_queued_file_creation_and_view_delivery() {
        for interruption in ["page", "store"] {
            let mut fixture = Fixture::new();
            let page = fixture.page("vmux://tools/homebrew");
            let path = fixture.store.paths.config_dir.join("tools/Brewfile");
            fixture.app.world_mut().trigger(UiEvent {
                page,
                payload: OpenRequest {
                    path: path.to_string_lossy().into_owned(),
                },
            });
            if interruption == "page" {
                fixture
                    .app
                    .world_mut()
                    .get_mut::<PageMetadata>(page)
                    .unwrap()
                    .url = "https://example.test/".into();
            } else {
                fixture
                    .app
                    .world_mut()
                    .entity_mut(fixture.registry)
                    .insert(Store::from((
                        fixture.directory.path().join("replacement"),
                        fixture.store.paths.home,
                    )));
            }
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                fixture.app.update();
                if fixture
                    .app
                    .world_mut()
                    .query::<&Work>()
                    .iter(fixture.app.world())
                    .next()
                    .is_none()
                {
                    break;
                }
                assert!(
                    Instant::now() < deadline,
                    "canceled file creation did not drain"
                );
                thread::sleep(Duration::from_millis(1));
            }
            assert!(!path.exists(), "{interruption}");
            assert!(
                fixture
                    .app
                    .world_mut()
                    .resource_mut::<Messages<PageOpenRequest>>()
                    .drain()
                    .next()
                    .is_none(),
                "{interruption}"
            );
        }
    }
}
