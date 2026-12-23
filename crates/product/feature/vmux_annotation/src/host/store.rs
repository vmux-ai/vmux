use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use bevy_app::prelude::{App, Plugin, Update};
use bevy_ecs::prelude::{
    Commands, Component, Entity, IntoScheduleConfigs, MessageWriter, Name, Or, Query, Res, Single,
    With,
};
use bevy_ecs::schedule::SystemCondition;
use bevy_ecs::schedule::common_conditions::{any_with_component, resource_changed};
use bevy_ecs::system::SystemParam;
use vmux_api::annotation::{
    AnnotationAnchor, AnnotationDraft, AnnotationDragOrigin, AnnotationDragPreview,
    AnnotationHoverTarget, AnnotationItem, AnnotationStatus, AnnotationTool, AnnotationUiState,
    StoredSpaceAnnotations,
};
use vmux_ecs::{PageMetadata, UiState, UiStateEmitSet, UiStateWrite};

use super::AnnotationSet;
pub use vmux_ecs::overlay::ActiveAnnotationSpace;

const MAX_STORE_BYTES: u64 = 4 * 1024 * 1024;

pub(super) struct StorePlugin;

impl Plugin for StorePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ActiveAnnotationSpace>()
            .add_systems(
                Update,
                (
                    sync_active_space.run_if(resource_changed::<ActiveAnnotationSpace>),
                    load_space_annotations.run_if(space_needs_load),
                )
                    .chain()
                    .in_set(AnnotationSet::Sync),
            )
            .add_systems(
                Update,
                save_dirty_annotations
                    .in_set(AnnotationSet::Persist)
                    .run_if(store_is_dirty),
            )
            .add_systems(
                Update,
                project_ui_state
                    .in_set(AnnotationSet::Project)
                    .before(UiStateEmitSet)
                    .run_if(
                        any_with_component::<UiState<AnnotationUiState>>
                            .or_else(any_with_component::<PageMetadata>),
                    ),
            );
        if app
            .world_mut()
            .query::<&AnnotationState>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut().spawn((
                Name::new("Annotation space"),
                AnnotationState::default(),
                super::enrich::HoverSnapshotCache::default(),
            ));
        }
    }
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub(super) struct AnnotationRecord {
    pub(super) item: AnnotationItem,
}

#[derive(Component, Clone, Debug)]
pub(super) struct AnnotationState {
    pub(super) store_root: Option<PathBuf>,
    pub(super) active_space_id: String,
    pub(super) loaded_space_id: Option<String>,
    pub(super) mode_active: bool,
    pub(super) tray_open: bool,
    pub(super) tool: AnnotationTool,
    pub(super) next_number: u32,
    pub(super) drag_origin: Option<AnnotationDragOrigin>,
    pub(super) drag_preview: Option<AnnotationDragPreview>,
    pub(super) hover_target: Option<AnnotationHoverTarget>,
    pub(super) draft: Option<AnnotationDraft>,
    pub(super) quick_note_draft: String,
    pub(super) last_error: Option<String>,
    pub(super) dirty_store: bool,
    pub(super) dirty_ui: bool,
}

impl Default for AnnotationState {
    fn default() -> Self {
        Self {
            store_root: None,
            active_space_id: "default".to_string(),
            loaded_space_id: None,
            mode_active: false,
            tray_open: false,
            tool: AnnotationTool::Auto,
            next_number: 1,
            drag_origin: None,
            drag_preview: None,
            hover_target: None,
            draft: None,
            quick_note_draft: String::new(),
            last_error: None,
            dirty_store: false,
            dirty_ui: true,
        }
    }
}

#[derive(SystemParam)]
pub(super) struct AnnotationRecords<'w, 's> {
    pub(super) state: Single<'w, 's, &'static mut AnnotationState>,
    pub(super) commands: Commands<'w, 's>,
    capture_writer: MessageWriter<'w, super::capture::AnnotationCaptureRequest>,
    enrich_writer: MessageWriter<'w, super::enrich::AnnotationDomEnrichRequest>,
}

impl AnnotationRecords<'_, '_> {
    pub(super) fn create_in(
        state: &mut AnnotationState,
        commands: &mut Commands,
        capture_writer: &mut MessageWriter<super::capture::AnnotationCaptureRequest>,
        enrich_writer: &mut MessageWriter<super::enrich::AnnotationDomEnrichRequest>,
        anchor: AnnotationAnchor,
        body: String,
    ) -> Option<AnnotationItem> {
        let trimmed = body.trim().to_string();
        if trimmed.is_empty() {
            return None;
        }
        let number = state.next_number.max(1);
        state.next_number = number.saturating_add(1);
        let now = WallTimestamp(SystemTime::now()).secs();
        let item = AnnotationItem {
            id: format!("ann-{}-{number}", state.active_space_id),
            number,
            space_id: state.active_space_id.clone(),
            anchor,
            body: trimmed,
            status: AnnotationStatus::Open,
            created_at_secs: now,
            updated_at_secs: now,
        };
        commands.spawn(AnnotationRecord { item: item.clone() });
        match &item.anchor {
            AnnotationAnchor::VisualRegion { url, region, .. } => {
                let has_coords = region.x_bp > 0
                    || region.y_bp > 0
                    || region.width_bp > 0
                    || region.height_bp > 0;
                if has_coords && region.crop_path.is_none() {
                    capture_writer.write(super::capture::AnnotationCaptureRequest {
                        annotation_id: item.id.clone(),
                        number: item.number,
                        region: region.clone(),
                    });
                }
                if has_coords && (url.starts_with("http://") || url.starts_with("https://")) {
                    let cx = region.x_bp.saturating_add(region.width_bp / 2).min(10_000);
                    let cy = region.y_bp.saturating_add(region.height_bp / 2).min(10_000);
                    enrich_writer.write(super::enrich::AnnotationDomEnrichRequest {
                        annotation_id: item.id.clone(),
                        x_bp: cx,
                        y_bp: cy,
                    });
                }
            }
            AnnotationAnchor::ImageRegion { region, .. }
            | AnnotationAnchor::BrowserElement { region, .. } => {
                if region.crop_path.is_none() {
                    capture_writer.write(super::capture::AnnotationCaptureRequest {
                        annotation_id: item.id.clone(),
                        number: item.number,
                        region: region.clone(),
                    });
                }
            }
            AnnotationAnchor::DiffLine { .. } | AnnotationAnchor::CodeRange { .. } => {}
        }
        state.dirty_store = true;
        state.dirty_ui = true;
        state.last_error = None;
        Some(item)
    }

    pub(super) fn create(
        &mut self,
        anchor: AnnotationAnchor,
        body: String,
    ) -> Option<AnnotationItem> {
        Self::create_in(
            &mut self.state,
            &mut self.commands,
            &mut self.capture_writer,
            &mut self.enrich_writer,
            anchor,
            body,
        )
    }
}

pub(super) struct StoreFilePath<'a>(pub(super) &'a Path, pub(super) &'a str);

impl StoreFilePath<'_> {
    pub(super) fn resolve(self) -> PathBuf {
        let safe: String = self
            .1
            .chars()
            .map(|ch| {
                if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
                    ch
                } else {
                    '_'
                }
            })
            .collect();
        let name = if safe.is_empty() { "default" } else { &safe };
        self.0.join(format!("{name}.ron"))
    }
}

pub(super) struct WallTimestamp(pub(super) SystemTime);

impl WallTimestamp {
    pub(super) fn secs(self) -> u64 {
        self.0
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| duration.as_secs())
    }
}

fn space_needs_load(states: Query<&AnnotationState>) -> bool {
    states
        .iter()
        .any(|state| state.loaded_space_id.as_deref() != Some(state.active_space_id.as_str()))
}

fn store_is_dirty(states: Query<&AnnotationState>) -> bool {
    states.iter().any(|state| state.dirty_store)
}

fn sync_active_space(active: Res<ActiveAnnotationSpace>, mut state: Single<&mut AnnotationState>) {
    if !active.0.is_empty() && state.active_space_id != active.0 {
        state.active_space_id = active.0.clone();
        state.mode_active = false;
        state.drag_origin = None;
        state.drag_preview = None;
        state.hover_target = None;
        state.draft = None;
        state.dirty_ui = true;
    }
}

fn load_space_annotations(
    existing: Query<(Entity, &AnnotationRecord)>,
    mut state: Single<&mut AnnotationState>,
    mut commands: Commands,
) {
    let root = state.store_root.clone().unwrap_or_else(|| {
        vmux_profile::ProfilePaths::current()
            .profile()
            .join("annotations")
    });
    if state.dirty_store
        && let Some(prev_space) = state.loaded_space_id.as_deref()
    {
        let mut prev_items: Vec<AnnotationItem> = existing
            .iter()
            .filter(|(_, rec)| rec.item.space_id == prev_space)
            .map(|(_, rec)| rec.item.clone())
            .collect();
        prev_items.sort_by_key(|item| item.number);
        let stored = StoredSpaceAnnotations {
            version: 1,
            next_number: state.next_number,
            items: prev_items,
        };
        let prev_path = StoreFilePath(&root, prev_space).resolve();
        if let Ok(serialized) = ron::ser::to_string_pretty(&stored, ron::ser::PrettyConfig::new()) {
            let _ =
                vmux_path::AtomicFile::write_with_mode(&prev_path, serialized.as_bytes(), 0o644);
        }
    }
    for (entity, _) in &existing {
        commands.entity(entity).despawn();
    }
    let path = StoreFilePath(&root, &state.active_space_id).resolve();
    let loaded = match vmux_path::BoundedFile::read_regular_to_string(&path, MAX_STORE_BYTES) {
        Ok(raw) => ron::from_str::<StoredSpaceAnnotations>(&raw)
            .map_err(|error| format!("invalid annotations store: {error}")),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(StoredSpaceAnnotations {
            version: 1,
            next_number: 1,
            items: Vec::new(),
        }),
        Err(error) => Err(error.to_string()),
    };
    match loaded {
        Ok(stored) => {
            let max_num = stored.items.iter().map(|i| i.number).max().unwrap_or(0);
            state.next_number = stored.next_number.max(max_num.saturating_add(1)).max(1);
            for item in stored.items {
                commands.spawn(AnnotationRecord { item });
            }
            state.last_error = None;
        }
        Err(error) => {
            state.next_number = 1;
            state.last_error = Some(error);
        }
    }
    state.loaded_space_id = Some(state.active_space_id.clone());
    state.dirty_store = false;
    state.dirty_ui = true;
}

fn save_dirty_annotations(
    records: Query<&AnnotationRecord>,
    mut state: Single<&mut AnnotationState>,
) {
    let root = state.store_root.clone().unwrap_or_else(|| {
        vmux_profile::ProfilePaths::current()
            .profile()
            .join("annotations")
    });
    let mut items: Vec<AnnotationItem> = records
        .iter()
        .filter(|rec| rec.item.space_id == state.active_space_id)
        .map(|rec| rec.item.clone())
        .collect();
    items.sort_by_key(|item| item.number);
    let stored = StoredSpaceAnnotations {
        version: 1,
        next_number: state.next_number,
        items,
    };
    let path = StoreFilePath(&root, &state.active_space_id).resolve();
    let write_res = ron::ser::to_string_pretty(&stored, ron::ser::PrettyConfig::new())
        .map_err(|error| error.to_string())
        .and_then(|serialized| {
            vmux_path::AtomicFile::write_with_mode(&path, serialized.as_bytes(), 0o644)
                .map_err(|error| error.to_string())
        });
    if let Err(error) = write_res {
        state.last_error = Some(error);
        state.dirty_ui = true;
    }
    state.dirty_store = false;
}

#[allow(clippy::type_complexity)]
fn project_ui_state(
    records: Query<&AnnotationRecord>,
    targets: Query<
        (
            Entity,
            Option<&PageMetadata>,
            Option<&UiState<AnnotationUiState>>,
        ),
        Or<(With<UiState<AnnotationUiState>>, With<PageMetadata>)>,
    >,
    mut state: Single<&mut AnnotationState>,
    mut commands: Commands,
) {
    let mut active_targets = Vec::new();
    let mut needs_init = false;
    for (entity, metadata, existing) in &targets {
        let is_git_page = metadata.is_some_and(|meta| meta.url.starts_with("git://"));
        if existing.is_none() && !is_git_page {
            continue;
        }
        if existing.is_none_or(|current| {
            current.retained.as_ref().is_none() && current.updates.as_slice().is_empty()
        }) {
            needs_init = true;
        }
        active_targets.push((entity, existing));
    }
    if !state.dirty_ui && !needs_init {
        return;
    }
    let mut items: Vec<AnnotationItem> = records
        .iter()
        .filter(|rec| rec.item.space_id == state.active_space_id)
        .map(|rec| rec.item.clone())
        .collect();
    items.sort_by_key(|item| item.number);
    let open_count = items
        .iter()
        .filter(|item| item.status == AnnotationStatus::Open)
        .count() as u32;
    let snapshot = AnnotationUiState {
        mode_active: state.mode_active,
        tray_open: state.tray_open,
        tool: state.tool,
        space_id: state.active_space_id.clone(),
        open_count,
        items,
        drag_origin: state.drag_origin.clone(),
        drag_preview: state.drag_preview.clone(),
        hover_target: state.hover_target.clone(),
        draft: state.draft.clone(),
        quick_note_draft: state.quick_note_draft.clone(),
        last_error: state.last_error.clone(),
    };
    for (entity, existing) in active_targets {
        if existing.is_some_and(|current| {
            current.retained.as_ref() == Some(&snapshot)
                || current.updates.as_slice().last() == Some(&snapshot)
        }) {
            continue;
        }
        commands.trigger(UiStateWrite::<AnnotationUiState>::from_event(
            entity, &snapshot,
        ));
    }
    state.dirty_ui = false;
}

#[cfg(test)]
mod tests {
    use super::*;
    use vmux_api::annotation::{
        AnnotationClearResolvedRequest, AnnotationCreateRequest, AnnotationDraftBodyRequest,
        AnnotationDraftCommitRequest, AnnotationDragEndRequest, AnnotationDragStartRequest,
        AnnotationModeToggleRequest, AnnotationStatusRequest, VisualRegion,
    };
    use vmux_ecs::UiEvent;

    fn test_app(root: PathBuf) -> App {
        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            vmux_ecs::UiIpcPlugin,
            vmux_feature::RegistryPlugin,
            crate::AnnotationPlugin,
        ));
        app.world_mut()
            .query::<&mut AnnotationState>()
            .single_mut(app.world_mut())
            .unwrap()
            .store_root = Some(root);
        app.world_mut()
            .insert_resource(ActiveAnnotationSpace("space-pr".to_string()));
        app
    }

    fn read_stored(dir: &Path, space: &str) -> StoredSpaceAnnotations {
        let path = StoreFilePath(dir, space).resolve();
        let raw = vmux_path::BoundedFile::read_regular_to_string(&path, MAX_STORE_BYTES).unwrap();
        ron::from_str(&raw).unwrap()
    }

    #[test]
    fn pin_drag_create_resolve_and_persist_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = test_app(dir.path().to_path_buf());
        let page = app
            .world_mut()
            .spawn(UiState::<AnnotationUiState>::default())
            .id();
        app.update();

        app.world_mut().trigger(UiEvent {
            page,
            payload: AnnotationModeToggleRequest {
                active: Some(true),
                tool: Some(AnnotationTool::Auto),
            },
        });
        app.world_mut().trigger(UiEvent {
            page,
            payload: AnnotationDragStartRequest {
                x_bp: 1200,
                y_bp: 2400,
            },
        });
        app.world_mut().trigger(UiEvent {
            page,
            payload: AnnotationDragEndRequest {
                x_bp: 4200,
                y_bp: 5400,
                url: "file:///tmp/mockup.png".to_string(),
                title: "mockup.png".to_string(),
                page_kind: "image".to_string(),
            },
        });
        app.world_mut().trigger(UiEvent {
            page,
            payload: AnnotationDraftBodyRequest {
                body: "Match translucent card radius".to_string(),
            },
        });
        app.world_mut().trigger(UiEvent {
            page,
            payload: AnnotationDraftCommitRequest,
        });
        app.update();

        let stored = read_stored(dir.path(), "space-pr");
        assert_eq!(stored.items.len(), 1);
        assert_eq!(stored.items[0].number, 1);
        assert_eq!(stored.items[0].body, "Match translucent card radius");
        match &stored.items[0].anchor {
            AnnotationAnchor::VisualRegion { url, region, .. } => {
                assert_eq!(url, "file:///tmp/mockup.png");
                assert_eq!(region.x_bp, 1200);
                assert_eq!(region.y_bp, 2400);
                assert_eq!(region.width_bp, 3000);
                assert_eq!(region.height_bp, 3000);
            }
            other => panic!("unexpected anchor: {other:?}"),
        }

        let mut app2 = test_app(dir.path().to_path_buf());
        app2.update();
        let mut q = app2.world_mut().query::<&AnnotationRecord>();
        let reloaded: Vec<_> = q.iter(app2.world()).collect();
        assert_eq!(reloaded.len(), 1);
        assert_eq!(reloaded[0].item.body, "Match translucent card radius");
    }

    #[test]
    fn small_drag_creates_point_pin_and_clear_resolved_prunes_only_resolved() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = test_app(dir.path().to_path_buf());
        let page = app
            .world_mut()
            .spawn(UiState::<AnnotationUiState>::default())
            .id();
        app.update();

        app.world_mut().trigger(UiEvent {
            page,
            payload: AnnotationCreateRequest {
                anchor: AnnotationAnchor::VisualRegion {
                    url: "https://example.com".into(),
                    title: "Example".into(),
                    page_kind: "browser".into(),
                    region: VisualRegion {
                        x_bp: 540,
                        y_bp: 620,
                        width_bp: 0,
                        height_bp: 0,
                        crop_path: None,
                        context_path: None,
                    },
                },
                body: "First note".into(),
            },
        });
        app.world_mut().trigger(UiEvent {
            page,
            payload: AnnotationCreateRequest {
                anchor: AnnotationAnchor::CodeRange {
                    file_path: "src/main.rs".into(),
                    start_line: 12,
                    end_line: 18,
                    symbol: Some("main".into()),
                    code_excerpt: "fn main() {}".into(),
                },
                body: "Second note".into(),
            },
        });
        app.update();

        app.world_mut().trigger(UiEvent {
            page,
            payload: AnnotationStatusRequest {
                id: "ann-space-pr-1".into(),
                status: AnnotationStatus::Resolved,
            },
        });
        app.world_mut().trigger(UiEvent {
            page,
            payload: AnnotationClearResolvedRequest,
        });
        app.update();

        let stored = read_stored(dir.path(), "space-pr");
        assert_eq!(stored.items.len(), 1);
        assert_eq!(stored.items[0].id, "ann-space-pr-2");
    }

    #[test]
    fn git_pages_receive_annotation_ui_state_projection_automatically() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = test_app(dir.path().to_path_buf());
        app.world_mut()
            .insert_resource(ActiveAnnotationSpace("git-space".to_string()));
        app.update();

        app.world_mut().trigger(UiEvent {
            page: Entity::PLACEHOLDER,
            payload: AnnotationCreateRequest {
                anchor: AnnotationAnchor::DiffLine {
                    repo_root: "/work/repo".into(),
                    file_path: "src/router.rs".into(),
                    side: vmux_api::annotation::AnnotationDiffSide::Right,
                    start_line: 42,
                    end_line: 42,
                    hunk_header: String::new(),
                    code_excerpt: String::new(),
                },
                body: "Cap retry backoff".into(),
            },
        });
        app.update();

        let git_page = app
            .world_mut()
            .spawn(PageMetadata {
                url: "git:///work/repo".into(),
                title: "Git".into(),
                ..Default::default()
            })
            .id();
        app.update();

        let projected = app
            .world()
            .get::<UiState<AnnotationUiState>>(git_page)
            .and_then(|state| {
                state
                    .retained
                    .as_ref()
                    .or_else(|| state.updates.as_slice().last())
            })
            .expect("git:// page should receive AnnotationUiState projection");
        assert_eq!(projected.open_count, 1);
        assert_eq!(projected.items.len(), 1);
        assert_eq!(projected.items[0].body, "Cap retry backoff");
    }
}
