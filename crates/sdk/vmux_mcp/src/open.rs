use std::io::Write;
use std::path::PathBuf;

use bevy::ecs::lifecycle::HookContext;
use bevy::ecs::world::DeferredWorld;
use bevy::prelude::*;
use vmux_ecs::{
    JobWake, Operation, OperationBundle, OperationPolicy, OperationRetained, OperationState,
    OperationTarget, PageMetadata, PageOpenRequest, PageOpenTarget, UiEvent,
};
use vmux_job::{
    BlockingSubmit, BlockingTaskFailed, BlockingTaskPlugin, BlockingTaskRunning, JobSet, Lane,
};

use crate::presentation::State;
use crate::route::ToolRoute;
use vmux_tool::ToolStore;
use vmux_tool::io::PathChanged;
use vmux_tool::state::ToolOpenRequest;
use vmux_tool::tool_inventory::Registry;

pub(crate) struct ToolOpenPlugin;

impl Plugin for ToolOpenPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(BlockingTaskPlugin::<CreateEmptyFileOutcome>::default())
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
    store: ToolStore,
    path: PathBuf,
}

fn accept(
    trigger: On<UiEvent<ToolOpenRequest>>,
    pages: Query<(&State, &PageMetadata)>,
    stores: Query<(Entity, &ToolStore), With<Registry>>,
    mut requests: MessageWriter<PageOpenRequest>,
    mut commands: Commands,
) {
    let page = trigger.event_target();
    let Ok((state, metadata)) = pages.get(page) else {
        return;
    };
    if ToolRoute::parse(&metadata.url).is_none() {
        return;
    }
    let Ok((registry, store)) = stores.single() else {
        return;
    };
    if !crate::presentation::PageStates::is_bound(state, registry, store) {
        return;
    }
    let path = PathBuf::from(trigger.event().payload.path.trim());
    let Ok(url) = url::Url::from_file_path(&path) else {
        return;
    };
    let mcp_config = path == store.paths.config_dir().join("mcp.ron");
    if path != store.paths.brewfile_path() && !mcp_config {
        requests.write(PageOpenRequest {
            target: PageOpenTarget::NewStack,
            url: url.to_string(),
            request_id: None,
        });
        return;
    }
    let initial = if mcp_config {
        String::try_from(&crate::mcp_config::McpConfigFile::default())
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
    stores: Query<&ToolStore, With<Registry>>,
    mut commands: Commands,
) {
    for (entity, work) in &work {
        let valid = pages.get(work.page).is_ok_and(|(state, metadata)| {
            state.generation == work.generation
                && crate::presentation::PageStates::is_bound(state, work.registry, &work.store)
                && ToolRoute::parse(&metadata.url).is_some()
        }) && stores.get(work.registry).ok() == Some(&work.store);
        if !valid {
            commands.entity(entity).insert(OperationState::Canceled);
        }
    }
}

type OpenWork<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Work,
        &'static OperationState,
        Option<&'static CreateEmptyFileOutcome>,
        Option<&'static BlockingTaskFailed<CreateEmptyFileOutcome>>,
        Has<CreateEmptyFile>,
    ),
>;

fn finish(
    work: OpenWork<'_, '_>,
    captures: Query<&OperationTarget, With<vmux_job::JobCapture>>,
    pages: Query<(&State, &PageMetadata)>,
    stores: Query<&ToolStore, With<Registry>>,
    mut requests: MessageWriter<PageOpenRequest>,
    mut commands: Commands,
) {
    for (entity, work, state, outcome, failed, requested) in &work {
        if requested || captures.iter().any(|target| target.entity() == entity) {
            continue;
        }
        let valid = pages.get(work.page).is_ok_and(|(state, metadata)| {
            state.generation == work.generation
                && crate::presentation::PageStates::is_bound(state, work.registry, &work.store)
                && ToolRoute::parse(&metadata.url).is_some()
        }) && stores.get(work.registry).ok() == Some(&work.store);
        if *state == OperationState::Running && valid {
            if outcome.is_none() && failed.is_none() {
                continue;
            }
            if let Some(CreateEmptyFileOutcome(Err(error))) = outcome {
                bevy::log::warn!("could not create managed Brewfile: {error}");
            } else if let Some(failed) = failed {
                bevy::log::warn!("could not create managed Brewfile: {}", failed.error);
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

type PendingCreateEmptyFile<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static CreateEmptyFile,
        &'static OperationState,
        Option<&'static OperationPolicy>,
        Has<vmux_ecs::OperationAdmitted>,
    ),
    (
        With<Operation>,
        Without<BlockingTaskRunning<CreateEmptyFileOutcome>>,
    ),
>;

fn submit_create_empty_file(
    pending: PendingCreateEmptyFile<'_, '_>,
    mut submit: BlockingSubmit,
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
        if submit.spawn_with_cancel(entity, Lane::Short, move |cancel| {
            let result = (|| {
                if cancel.is_canceled() {
                    return Err("file creation canceled".into());
                }
                if !job.path.is_absolute() {
                    return Err("file creation requires an absolute path".into());
                }
                let parent = job.path.parent().ok_or("file path has no parent")?;
                std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
                if cancel.is_canceled() {
                    return Err("file creation canceled".into());
                }
                match std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(job.path)
                {
                    Ok(mut file) => {
                        if !job.initial.is_empty() {
                            file.write_all(&job.initial)
                                .map_err(|error| error.to_string())?;
                        }
                        Ok(PathChanged(true))
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                        Ok(PathChanged(false))
                    }
                    Err(error) => Err(error.to_string()),
                }
            })();
            CreateEmptyFileOutcome(result)
        }) {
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
    use super::*;
    use crate::presentation::tests::Fixture;
    use std::time::{Duration, Instant};

    #[test]
    fn opening_the_managed_brewfile_creates_only_missing_files_and_preserves_foreign_contents() {
        let mut fixture = Fixture::new();
        let page = fixture.page("vmux://tools/homebrew");
        let path = fixture.store.paths.brewfile_path();
        for existing in [false, true] {
            if existing {
                std::fs::write(&path, b"# existing native configuration\n").unwrap();
            }
            fixture.app.world_mut().trigger(UiEvent {
                page,
                payload: ToolOpenRequest {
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
                std::thread::sleep(Duration::from_millis(1));
            };
            assert_eq!(requests.len(), 1);
            assert_eq!(
                requests[0].url,
                url::Url::from_file_path(&path).unwrap().to_string()
            );
            assert_eq!(
                std::fs::read(&path).unwrap(),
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
            let path = fixture.store.paths.brewfile_path();
            fixture.app.world_mut().trigger(UiEvent {
                page,
                payload: ToolOpenRequest {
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
                    .insert(ToolStore::new(
                        fixture.directory.path().join("replacement"),
                        fixture.store.paths.home(),
                    ));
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
                std::thread::sleep(Duration::from_millis(1));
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
