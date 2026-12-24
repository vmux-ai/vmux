use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::{
    Added, Commands, Component, Entity, IntoScheduleConfigs, Message, MessageReader, MessageWriter,
    Name, Or, Query, Res, ResMut, Resource, With,
};
use serde::{Deserialize, Serialize};
use vmux_ecs::{IoTask, IoTaskPlugin, IoTaskSet, TaskError};
use vmux_path::{AtomicFile, BoundedFile, FileCodecError};

const DEFAULT_MIN_WIDTH: u32 = 320;
const DEFAULT_MIN_HEIGHT: u32 = 240;
const MAX_STATE_BYTES: u64 = 1024 * 1024;

#[derive(Clone, Copy, Debug, Default)]
pub struct WindowStatePlugin;

impl Plugin for WindowStatePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(IoTaskPlugin::<(SaveStateOutcome, LoadStateOutcome)>::default())
            .init_resource::<WindowStateStore>()
            .add_message::<RecordWindowGeometryRequest>()
            .add_message::<SaveWindowStatesRequest>()
            .add_message::<LoadWindowStatesRequest>()
            .add_message::<WindowStatesLoaded>()
            .add_message::<WindowStatesSaved>()
            .add_message::<WindowStateIoFailed>()
            .configure_sets(
                Update,
                (
                    WindowStateSet::Finish,
                    WindowStateSet::Record,
                    WindowStateSet::Dispatch,
                )
                    .chain()
                    .after(IoTaskSet::all()),
            )
            .add_systems(
                Update,
                (finish_load, finish_save).in_set(WindowStateSet::Finish),
            )
            .add_systems(Update, record.in_set(WindowStateSet::Record))
            .add_systems(
                Update,
                (dispatch_load, dispatch_save).in_set(WindowStateSet::Dispatch),
            );
    }
}

#[vmux_ecs::system_set]
pub enum WindowStateSet {
    Finish,
    Record,
    Dispatch,
}

#[derive(Component, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersistedWindowGeometry {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub maximized: bool,
    pub fullscreen: bool,
    pub display_id: Option<String>,
}

impl Default for PersistedWindowGeometry {
    fn default() -> Self {
        Self {
            x: 0,
            y: 0,
            width: 1280,
            height: 800,
            maximized: false,
            fullscreen: false,
            display_id: None,
        }
    }
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct DisplayWorkArea {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowGeometryError {
    ZeroWidth,
    ZeroHeight,
}

impl fmt::Display for WindowGeometryError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ZeroWidth => formatter.write_str("window geometry width must be non-zero"),
            Self::ZeroHeight => formatter.write_str("window geometry height must be non-zero"),
        }
    }
}

impl std::error::Error for WindowGeometryError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowGeometryClamp {
    pub geometry: PersistedWindowGeometry,
    pub min_width: u32,
    pub min_height: u32,
    pub work_area: Option<DisplayWorkArea>,
}

impl TryFrom<WindowGeometryClamp> for PersistedWindowGeometry {
    type Error = WindowGeometryError;

    fn try_from(input: WindowGeometryClamp) -> Result<Self, Self::Error> {
        let mut geometry = input.geometry;
        if geometry.width == 0 {
            return Err(WindowGeometryError::ZeroWidth);
        }
        if geometry.height == 0 {
            return Err(WindowGeometryError::ZeroHeight);
        }
        let min_width = input.min_width.max(1);
        let min_height = input.min_height.max(1);
        geometry.width = geometry.width.max(min_width);
        geometry.height = geometry.height.max(min_height);
        if let Some(area) = input.work_area
            && area.width > 0
            && area.height > 0
        {
            geometry.width = geometry.width.min(area.width);
            geometry.height = geometry.height.min(area.height);
            let width_span = area
                .width
                .saturating_sub(geometry.width)
                .min(i32::MAX as u32) as i32;
            let height_span = area
                .height
                .saturating_sub(geometry.height)
                .min(i32::MAX as u32) as i32;
            let max_x = area.x.saturating_add(width_span);
            let max_y = area.y.saturating_add(height_span);
            geometry.x = geometry.x.clamp(area.x, max_x);
            geometry.y = geometry.y.clamp(area.y, max_y);
        }
        Ok(geometry)
    }
}

#[derive(Resource, Clone, Debug, PartialEq, Eq)]
pub struct WindowStateStore {
    pub path: PathBuf,
    pub entries: BTreeMap<String, PersistedWindowGeometry>,
    pub dirty: bool,
    pub clamp_min_width: u32,
    pub clamp_min_height: u32,
}

impl Default for WindowStateStore {
    fn default() -> Self {
        Self {
            path: PathBuf::new(),
            entries: BTreeMap::new(),
            dirty: false,
            clamp_min_width: DEFAULT_MIN_WIDTH,
            clamp_min_height: DEFAULT_MIN_HEIGHT,
        }
    }
}

#[derive(Component, Clone, Debug, PartialEq, Eq, Hash)]
pub struct WindowPersistenceKey(pub String);

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct RecordWindowGeometryRequest {
    pub key: String,
    pub geometry: PersistedWindowGeometry,
}

#[derive(Message, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SaveWindowStatesRequest;

#[derive(Message, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LoadWindowStatesRequest;

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowStatesLoaded {
    pub count: usize,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowStatesSaved {
    pub count: usize,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct WindowStateIoFailed {
    pub error: String,
}

#[derive(Component)]
struct SaveStateTask;

#[derive(Component)]
struct SaveStateOutcome {
    count: usize,
}

#[derive(Component)]
struct LoadStateTask;

#[derive(Component)]
struct LoadStateOutcome {
    entries: BTreeMap<String, PersistedWindowGeometry>,
}

type ReadySaves<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        Option<&'static SaveStateOutcome>,
        Option<&'static TaskError<SaveStateOutcome>>,
    ),
    (
        With<SaveStateTask>,
        Or<(Added<SaveStateOutcome>, Added<TaskError<SaveStateOutcome>>)>,
    ),
>;

type ReadyLoads<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        Option<&'static LoadStateOutcome>,
        Option<&'static TaskError<LoadStateOutcome>>,
    ),
    (
        With<LoadStateTask>,
        Or<(Added<LoadStateOutcome>, Added<TaskError<LoadStateOutcome>>)>,
    ),
>;

fn record(
    mut requests: MessageReader<RecordWindowGeometryRequest>,
    mut store: ResMut<WindowStateStore>,
    work_areas: Query<&DisplayWorkArea>,
    keyed_windows: Query<(Entity, &WindowPersistenceKey)>,
    mut commands: Commands,
) {
    let work_area = work_areas.iter().next().copied();
    for request in requests.read() {
        if request.key.trim().is_empty() {
            continue;
        }
        let clamp = WindowGeometryClamp {
            geometry: request.geometry.clone(),
            min_width: store.clamp_min_width,
            min_height: store.clamp_min_height,
            work_area,
        };
        let clamped = match PersistedWindowGeometry::try_from(clamp) {
            Ok(valid) => valid,
            Err(error) => {
                tracing::warn!(
                    "rejected invalid window geometry for {}: {error}",
                    request.key
                );
                continue;
            }
        };
        if store.entries.get(&request.key) != Some(&clamped) {
            store.entries.insert(request.key.clone(), clamped.clone());
            store.dirty = true;
        }
        for (entity, key) in &keyed_windows {
            if key.0 == request.key {
                commands.entity(entity).try_insert(clamped.clone());
            }
        }
    }
}

fn dispatch_save(
    mut requests: MessageReader<SaveWindowStatesRequest>,
    store: Res<WindowStateStore>,
    in_flight: Query<Entity, With<SaveStateTask>>,
    mut failed: MessageWriter<WindowStateIoFailed>,
    mut commands: Commands,
) {
    if requests.read().count() == 0 {
        return;
    }
    if store.path.as_os_str().is_empty() {
        failed.write(WindowStateIoFailed {
            error: "window state store path is empty".to_string(),
        });
        return;
    }
    for entity in &in_flight {
        commands.entity(entity).despawn();
    }
    let path = store.path.clone();
    let entries = store.entries.clone();
    let count = entries.len();
    commands.spawn((
        Name::new("Window state save"),
        SaveStateTask,
        IoTask::<SaveStateOutcome, String>::spawn(async move {
            AtomicFile::write_encoded(&path, &entries, serde_json::to_vec_pretty).map_err(
                |error| match error {
                    FileCodecError::Encode(error) | FileCodecError::Decode(error) => {
                        format!("serialize window state failed: {error}")
                    }
                    FileCodecError::Io(error) => format!("write window state failed: {error}"),
                },
            )?;
            Ok(SaveStateOutcome { count })
        }),
    ));
}

fn finish_save(
    ready: ReadySaves,
    mut store: ResMut<WindowStateStore>,
    mut saved: MessageWriter<WindowStatesSaved>,
    mut failed: MessageWriter<WindowStateIoFailed>,
    mut commands: Commands,
) {
    for (entity, outcome, error) in &ready {
        commands.entity(entity).despawn();
        if let Some(error) = error {
            failed.write(WindowStateIoFailed {
                error: error.to_string(),
            });
            continue;
        }
        if let Some(outcome) = outcome {
            store.dirty = false;
            saved.write(WindowStatesSaved {
                count: outcome.count,
            });
        }
    }
}

fn dispatch_load(
    mut requests: MessageReader<LoadWindowStatesRequest>,
    store: Res<WindowStateStore>,
    in_flight: Query<Entity, With<LoadStateTask>>,
    mut failed: MessageWriter<WindowStateIoFailed>,
    mut commands: Commands,
) {
    if requests.read().count() == 0 {
        return;
    }
    if store.path.as_os_str().is_empty() {
        failed.write(WindowStateIoFailed {
            error: "window state store path is empty".to_string(),
        });
        return;
    }
    for entity in &in_flight {
        commands.entity(entity).despawn();
    }
    let path = store.path.clone();
    commands.spawn((
        Name::new("Window state load"),
        LoadStateTask,
        IoTask::<LoadStateOutcome, String>::spawn(async move {
            let entries = BoundedFile::read_optional_decoded_str(&path, MAX_STATE_BYTES, |raw| {
                serde_json::from_str::<BTreeMap<String, PersistedWindowGeometry>>(raw)
            })
            .map_err(|error| match error {
                FileCodecError::Io(error) => format!("read window state failed: {error}"),
                FileCodecError::Decode(error) | FileCodecError::Encode(error) => {
                    format!("parse window state failed: {error}")
                }
            })?
            .unwrap_or_default();
            Ok(LoadStateOutcome { entries })
        }),
    ));
}

fn finish_load(
    ready: ReadyLoads,
    mut store: ResMut<WindowStateStore>,
    work_areas: Query<&DisplayWorkArea>,
    keyed_windows: Query<(Entity, &WindowPersistenceKey)>,
    mut loaded: MessageWriter<WindowStatesLoaded>,
    mut failed: MessageWriter<WindowStateIoFailed>,
    mut commands: Commands,
) {
    let work_area = work_areas.iter().next().copied();
    for (entity, outcome, error) in &ready {
        commands.entity(entity).despawn();
        if let Some(error) = error {
            failed.write(WindowStateIoFailed {
                error: error.to_string(),
            });
            continue;
        }
        let Some(outcome) = outcome else {
            continue;
        };
        let mut validated = BTreeMap::new();
        for (key, geometry) in &outcome.entries {
            if key.trim().is_empty() {
                continue;
            }
            let clamp = WindowGeometryClamp {
                geometry: geometry.clone(),
                min_width: store.clamp_min_width,
                min_height: store.clamp_min_height,
                work_area,
            };
            match PersistedWindowGeometry::try_from(clamp) {
                Ok(valid) => {
                    validated.insert(key.clone(), valid);
                }
                Err(error) => {
                    tracing::warn!("skipped corrupt persisted window geometry for {key}: {error}");
                }
            }
        }
        let count = validated.len();
        store.entries = validated;
        store.dirty = false;
        for (window_entity, key) in &keyed_windows {
            if let Some(geometry) = store.entries.get(&key.0) {
                commands.entity(window_entity).try_insert(geometry.clone());
            }
        }
        loaded.write(WindowStatesLoaded { count });
    }
}
