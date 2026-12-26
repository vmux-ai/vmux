use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::{
    Commands, Component, Entity, IntoScheduleConfigs, Message, MessageReader, MessageWriter, Name,
    Query, Single, With,
};
use serde::{Deserialize, Serialize};
use vmux_ecs::store::{
    DocumentFlushRequest, DocumentFormat, DocumentLoaded, DocumentPlugin, DocumentReloadRequest,
    DocumentSaved, DocumentStoreConfig, DocumentStoreSet,
};

const DEFAULT_MIN_WIDTH: u32 = 320;
const DEFAULT_MIN_HEIGHT: u32 = 240;
const MAX_STATE_BYTES: u64 = 1024 * 1024;

#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
struct WindowStateDocument(BTreeMap<String, PersistedWindowGeometry>);

#[derive(Clone, Copy, Debug, Default)]
pub struct WindowStatePlugin;

impl Plugin for WindowStatePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(DocumentPlugin::<WindowStateDocument>::new(
            DocumentStoreConfig {
                format: DocumentFormat::Json,
                pretty: true,
                trailing_newline: false,
                max_bytes: MAX_STATE_BYTES,
                recover_corrupt: false,
                auto_load: false,
                auto_save_on_change: false,
                ..Default::default()
            },
        ))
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
                .after(DocumentStoreSet::Collect)
                .before(DocumentStoreSet::Sync),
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
        if app
            .world_mut()
            .query_filtered::<Entity, With<WindowStateStore>>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut()
                .spawn((Name::new("Window state store"), WindowStateStore::default()));
        }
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

#[derive(Component, Clone, Debug, PartialEq, Eq)]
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

fn record(
    mut requests: MessageReader<RecordWindowGeometryRequest>,
    mut store: Single<&mut WindowStateStore>,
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
    store: Single<&WindowStateStore>,
    mut docs: Query<(
        &mut DocumentStoreConfig<WindowStateDocument>,
        &mut WindowStateDocument,
    )>,
    mut flush: MessageWriter<DocumentFlushRequest<WindowStateDocument>>,
    mut failed: MessageWriter<WindowStateIoFailed>,
) {
    if requests.read().count() == 0 {
        return;
    }
    let Ok((mut config, mut document)) = docs.single_mut() else {
        return;
    };
    if store.path.as_os_str().is_empty() {
        failed.write(WindowStateIoFailed {
            error: "window state store path is empty".to_string(),
        });
        return;
    }
    config.path = Some(store.path.clone());
    document.0 = store.entries.clone();
    flush.write(DocumentFlushRequest::default());
}

fn finish_save(
    mut events: MessageReader<DocumentSaved<WindowStateDocument>>,
    docs: Query<&WindowStateDocument>,
    mut store: Single<&mut WindowStateStore>,
    mut saved: MessageWriter<WindowStatesSaved>,
    mut failed: MessageWriter<WindowStateIoFailed>,
) {
    let Ok(document) = docs.single() else {
        return;
    };
    for event in events.read() {
        match &event.result {
            Ok(()) => {
                store.dirty = false;
                saved.write(WindowStatesSaved {
                    count: document.0.len(),
                });
            }
            Err(error) => {
                failed.write(WindowStateIoFailed {
                    error: error.to_string(),
                });
            }
        }
    }
}

fn dispatch_load(
    mut requests: MessageReader<LoadWindowStatesRequest>,
    store: Single<&WindowStateStore>,
    mut configs: Query<&mut DocumentStoreConfig<WindowStateDocument>>,
    mut reload: MessageWriter<DocumentReloadRequest<WindowStateDocument>>,
    mut failed: MessageWriter<WindowStateIoFailed>,
) {
    if requests.read().count() == 0 {
        return;
    }
    let Ok(mut config) = configs.single_mut() else {
        return;
    };
    if store.path.as_os_str().is_empty() {
        failed.write(WindowStateIoFailed {
            error: "window state store path is empty".to_string(),
        });
        return;
    }
    config.path = Some(store.path.clone());
    reload.write(DocumentReloadRequest::default());
}

fn finish_load(
    mut events: MessageReader<DocumentLoaded<WindowStateDocument>>,
    docs: Query<&WindowStateDocument>,
    mut store: Single<&mut WindowStateStore>,
    work_areas: Query<&DisplayWorkArea>,
    keyed_windows: Query<(Entity, &WindowPersistenceKey)>,
    mut loaded: MessageWriter<WindowStatesLoaded>,
    mut failed: MessageWriter<WindowStateIoFailed>,
    mut commands: Commands,
) {
    let Ok(document) = docs.single() else {
        return;
    };
    let work_area = work_areas.iter().next().copied();
    for event in events.read() {
        if let Err(error) = &event.result {
            failed.write(WindowStateIoFailed {
                error: error.to_string(),
            });
            continue;
        }
        let mut validated = BTreeMap::new();
        for (key, geometry) in &document.0 {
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
