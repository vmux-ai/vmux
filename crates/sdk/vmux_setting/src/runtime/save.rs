use std::time::Duration;

use bevy_app::{App, AppExit, Last, Plugin, Update};
use bevy_ecs::error::{ContextExt, Result as EcsResult, ResultSeverityExt};
use bevy_ecs::prelude::*;
use serde_json::Map;
use tracing::warn;
use vmux_ecs::time::{Clock, DeadlinePlugin, DeadlineReached, Debounce, Instant};
use vmux_ecs::watch::{SuppressWatchPath, WatchContentHash};
use vmux_manifest::settings::SettingsRegistry;

use super::persistence::{
    LastSelfWriteHash, SettingsFileLocation, SettingsPersistenceSet, SettingsSaveRequest,
    SettingsWriteRequest,
};
use super::{SettingsDefaults, SettingsDocument};

pub(super) const SAVE_DEBOUNCE_WINDOW: Duration = Duration::from_millis(400);

pub(super) struct SettingsSaveDebounce;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct SettingsSaveSet;

pub(super) struct SettingsSavePlugin;

impl Plugin for SettingsSavePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(DeadlinePlugin::<SettingsSaveDebounce>::default())
            .add_observer(flush)
            .add_message::<AppExit>()
            .add_systems(
                Update,
                (request, persist.pipe(record_write_hashes))
                    .chain()
                    .in_set(SettingsSaveSet)
                    .in_set(SettingsPersistenceSet),
            )
            .add_systems(Last, flush_on_exit.run_if(on_message::<AppExit>));
    }
}

fn request(
    mut reader: PopulatedMessageReader<SettingsSaveRequest>,
    runtime: Single<Entity, With<LastSelfWriteHash>>,
    clock: Option<Res<Clock>>,
    mut debounces: Query<&mut Debounce<SettingsSaveDebounce>>,
    mut commands: Commands,
) {
    reader.clear();
    let now = clock.as_deref().map_or_else(Instant::now, Instant::from);
    let due = now.checked_add(SAVE_DEBOUNCE_WINDOW).unwrap_or(now);
    if let Ok(mut state) = debounces.get_mut(*runtime) {
        let first = state.first_at.unwrap_or(now);
        (state.window, state.max_wait, state.first_at, state.due_at) =
            (SAVE_DEBOUNCE_WINDOW, None, Some(first), Some(due));
    } else {
        let mut state = Debounce::<SettingsSaveDebounce>::from(SAVE_DEBOUNCE_WINDOW);
        (state.first_at, state.due_at) = (Some(now), Some(due));
        commands.entity(*runtime).try_insert(state);
    }
}

fn flush(
    _trigger: On<DeadlineReached<SettingsSaveDebounce>>,
    registries: Query<&SettingsRegistry>,
    documents: Query<&SettingsDocument>,
    defaults: Query<&SettingsDefaults>,
    mut writes: MessageWriter<SettingsWriteRequest>,
) -> EcsResult {
    let registry = registries
        .iter()
        .next()
        .ok_or_else(|| "settings registry unavailable".to_string())
        .context("settings: debounced save serialize failed")
        .warn()?;
    let document = documents
        .iter()
        .next()
        .ok_or_else(|| "settings document unavailable".to_string())
        .context("settings: debounced save serialize failed")
        .warn()?;
    let empty = Map::new();
    let defaults = defaults
        .iter()
        .next()
        .map_or(&empty, |defaults| &defaults.values);
    let write =
        SettingsWriteRequest::try_from((registry, &document.values, defaults, &document.extra_ron))
            .context("settings: debounced save serialize failed")
            .warn()?;
    writes.write(write);
    Ok(())
}

fn flush_on_exit(world: &mut World) -> EcsResult {
    let debounce_entity = {
        let mut q = world.query_filtered::<Entity, With<Debounce<SettingsSaveDebounce>>>();
        q.iter(world).next()
    };
    let Some(debounce_entity) = debounce_entity else {
        return Ok(());
    };
    world
        .entity_mut(debounce_entity)
        .remove::<Debounce<SettingsSaveDebounce>>();

    let registry = world
        .query::<&SettingsRegistry>()
        .iter(world)
        .next()
        .cloned()
        .unwrap_or_default();
    let (mut values, extra_ron) = world
        .query::<&SettingsDocument>()
        .iter(world)
        .next()
        .map(|doc| (doc.values.clone(), doc.extra_ron.clone()))
        .unwrap_or_default();
    for entry in &registry.entries {
        let _ = (entry.snapshot_into_map)(world, &mut values);
    }
    let defaults = world
        .query::<&SettingsDefaults>()
        .iter(world)
        .next()
        .map(|d| d.values.clone())
        .unwrap_or_default();
    let ron_bytes = SettingsWriteRequest::try_from((&registry, &values, &defaults, &extra_ron))
        .context("settings: exit save serialize failed")
        .warn()?
        .ron_bytes;
    let path = world
        .query::<&SettingsFileLocation>()
        .iter(world)
        .next()
        .cloned()
        .context("settings: no config path; cannot persist")
        .warn()?;
    let hash_entity = world
        .query_filtered::<Entity, With<LastSelfWriteHash>>()
        .iter(world)
        .next();
    let bytes = ron_bytes.as_bytes();
    vmux_path::AtomicPublication::from((path.0.as_ref(), bytes))
        .result
        .with_context(|| format!("settings: failed to persist {}", path.0.display()))
        .warn()?;
    if let Some(entity) = hash_entity
        && let Some(mut last_hash) = world.get_mut::<LastSelfWriteHash>(entity)
    {
        *last_hash = LastSelfWriteHash::from(bytes);
    }
    if world.contains_resource::<Messages<SuppressWatchPath>>() {
        world.write_message(SuppressWatchPath {
            content_hash: Some(WatchContentHash::from(bytes)),
            ..SuppressWatchPath::from(&path.0)
        });
    }
    Ok(())
}

fn persist(
    mut reader: PopulatedMessageReader<SettingsWriteRequest>,
    path: Option<Single<&SettingsFileLocation>>,
    mut suppressions: Option<MessageWriter<SuppressWatchPath>>,
) -> Vec<Result<LastSelfWriteHash, String>> {
    let mut outcomes = Vec::new();
    for request in reader.read() {
        let Some(path) = path.as_deref() else {
            outcomes.push(Err("settings: no config path; cannot persist".to_string()));
            continue;
        };
        let bytes = request.ron_bytes.as_bytes();
        let outcome = vmux_path::AtomicPublication::from((path.0.as_ref(), bytes))
            .result
            .map(|()| {
                if let Some(suppressions) = suppressions.as_mut() {
                    suppressions.write(SuppressWatchPath {
                        content_hash: Some(WatchContentHash::from(bytes)),
                        ..SuppressWatchPath::from(&path.0)
                    });
                }
                LastSelfWriteHash::from(bytes)
            })
            .map_err(|error| format!("settings: failed to persist {}: {error}", path.0.display()));
        outcomes.push(outcome);
    }
    outcomes
}

fn record_write_hashes(
    In(outcomes): In<Vec<Result<LastSelfWriteHash, String>>>,
    mut last_hash: Single<&mut LastSelfWriteHash>,
) {
    for outcome in outcomes {
        match outcome {
            Ok(hash) => **last_hash = hash,
            Err(message) => warn!("{message}"),
        }
    }
}
