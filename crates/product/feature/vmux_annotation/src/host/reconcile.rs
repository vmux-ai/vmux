use std::path::{Path, PathBuf};
use std::time::SystemTime;

use bevy_app::prelude::{App, Plugin, Update};
use bevy_ecs::prelude::{IntoScheduleConfigs, MessageReader, On, Query, Single};
use bevy_ecs::schedule::common_conditions::{any_with_component, on_message};
use serde_json::Value;
use vmux_api::annotation::{
    AnnotationAnchor, AnnotationDiffSide, AnnotationReconcileRequest, AnnotationStatus,
    AnnotationTrayToggleRequest,
};
use vmux_ecs::UiEvent;
use vmux_ecs::browser::BrowserSnapshotResponse;

use super::AnnotationSet;
use super::store::{AnnotationRecord, AnnotationState, WallTimestamp};

const MAX_RECONCILE_FILE_BYTES: u64 = 2 * 1024 * 1024;
const LINE_TOLERANCE: usize = 2;

pub(super) struct ReconcilePlugin;

impl Plugin for ReconcilePlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(on_request)
            .add_observer(on_tray_open)
            .add_systems(
                Update,
                browser_snapshots
                    .in_set(AnnotationSet::Sync)
                    .run_if(on_message::<BrowserSnapshotResponse>)
                    .run_if(any_with_component::<AnnotationRecord>),
            );
    }
}

struct SnapshotElementMatcher<'a>(&'a Value);

impl SnapshotElementMatcher<'_> {
    fn url(&self) -> Option<&str> {
        self.0.get("url").and_then(Value::as_str)
    }

    fn contains(&self, css_selector: &str, role: &str, accessible_name: &str) -> bool {
        let Some(nodes) = self.0.get("nodes").and_then(Value::as_array) else {
            return true;
        };
        let expected_ref = css_selector
            .strip_prefix("[data-vmux-ref='")
            .and_then(|rest| rest.strip_suffix("']"))
            .and_then(|digits| digits.parse::<u64>().ok());
        let expected_role = role.trim().to_ascii_lowercase();
        let expected_name = accessible_name.trim().to_ascii_lowercase();
        for node in nodes {
            let node_role = node
                .get("role")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            let node_name = node
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            if !expected_name.is_empty() {
                if node_role == expected_role && node_name == expected_name {
                    return true;
                }
            } else if let Some(ref_id) = expected_ref
                && node.get("ref").and_then(Value::as_u64) == Some(ref_id)
                && (expected_role.is_empty() || node_role == expected_role)
            {
                return true;
            }
        }
        false
    }
}

struct FileAnchorVerifier<'a>(&'a AnnotationAnchor);

impl FileAnchorVerifier<'_> {
    fn is_stale(&self) -> bool {
        let (path, start_line, end_line, excerpt) = match self.0 {
            AnnotationAnchor::CodeRange {
                file_path,
                start_line,
                end_line,
                code_excerpt,
                ..
            } => (
                PathBuf::from(file_path.trim()),
                *start_line,
                *end_line,
                code_excerpt.trim(),
            ),
            AnnotationAnchor::DiffLine {
                repo_root,
                file_path,
                side: AnnotationDiffSide::Right,
                start_line,
                end_line,
                code_excerpt,
                ..
            } => {
                let candidate = Path::new(file_path.trim());
                let resolved = if candidate.is_absolute() {
                    candidate.to_path_buf()
                } else if !repo_root.trim().is_empty() {
                    Path::new(repo_root.trim()).join(candidate)
                } else {
                    return false;
                };
                (resolved, *start_line, *end_line, code_excerpt.trim())
            }
            _ => return false,
        };
        if !path.is_absolute() || start_line == 0 {
            return false;
        }
        let raw =
            match vmux_path::BoundedFile::read_regular_to_string(&path, MAX_RECONCILE_FILE_BYTES) {
                Ok(content) => content,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => return true,
                Err(_) => return false,
            };
        let lines: Vec<&str> = raw.lines().collect();
        if (start_line as usize) > lines.len() {
            return true;
        }
        if excerpt.is_empty() {
            return false;
        }
        let from = (start_line as usize).saturating_sub(1 + LINE_TOLERANCE);
        let to = (end_line.max(start_line) as usize)
            .saturating_add(LINE_TOLERANCE)
            .min(lines.len());
        !lines[from..to].iter().any(|line| line.contains(excerpt))
    }
}

fn browser_snapshots(
    mut responses: MessageReader<BrowserSnapshotResponse>,
    mut records: Query<&mut AnnotationRecord>,
    mut state: Single<&mut AnnotationState>,
) {
    let now = WallTimestamp(SystemTime::now()).secs();
    for response in responses.read() {
        let Ok(raw_json) = &response.result else {
            continue;
        };
        let Ok(parsed) = serde_json::from_str::<Value>(raw_json) else {
            continue;
        };
        let matcher = SnapshotElementMatcher(&parsed);
        let Some(snapshot_url) = matcher.url() else {
            continue;
        };
        for mut record in &mut records {
            if record.item.space_id != state.active_space_id {
                continue;
            }
            if !matches!(
                record.item.status,
                AnnotationStatus::Open | AnnotationStatus::Dispatched
            ) {
                continue;
            }
            let AnnotationAnchor::BrowserElement {
                url,
                css_selector,
                role,
                accessible_name,
                ..
            } = &record.item.anchor
            else {
                continue;
            };
            if url != snapshot_url {
                continue;
            }
            if !matcher.contains(css_selector, role, accessible_name) {
                record.item.status = AnnotationStatus::Stale;
                record.item.updated_at_secs = now;
                state.dirty_store = true;
                state.dirty_ui = true;
            }
        }
    }
}

fn on_request(
    _trigger: On<UiEvent<AnnotationReconcileRequest>>,
    mut records: Query<&mut AnnotationRecord>,
    mut state: Single<&mut AnnotationState>,
) {
    let now = WallTimestamp(SystemTime::now()).secs();
    for mut record in &mut records {
        if record.item.space_id != state.active_space_id {
            continue;
        }
        if !matches!(
            record.item.status,
            AnnotationStatus::Open | AnnotationStatus::Dispatched
        ) {
            continue;
        }
        if FileAnchorVerifier(&record.item.anchor).is_stale() {
            record.item.status = AnnotationStatus::Stale;
            record.item.updated_at_secs = now;
            state.dirty_store = true;
            state.dirty_ui = true;
        }
    }
}

fn on_tray_open(
    trigger: On<UiEvent<AnnotationTrayToggleRequest>>,
    mut records: Query<&mut AnnotationRecord>,
    mut state: Single<&mut AnnotationState>,
) {
    let opening = trigger.event().payload.open.unwrap_or(!state.tray_open);
    if !opening {
        return;
    }
    let now = WallTimestamp(SystemTime::now()).secs();
    for mut record in &mut records {
        if record.item.space_id != state.active_space_id {
            continue;
        }
        if !matches!(
            record.item.status,
            AnnotationStatus::Open | AnnotationStatus::Dispatched
        ) {
            continue;
        }
        if FileAnchorVerifier(&record.item.anchor).is_stale() {
            record.item.status = AnnotationStatus::Stale;
            record.item.updated_at_secs = now;
            state.dirty_store = true;
            state.dirty_ui = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ActiveAnnotationSpace;
    use bevy_ecs::prelude::Entity;
    use vmux_api::annotation::{AnnotationCreateRequest, VisualRegion};

    #[test]
    fn browser_snapshot_marks_missing_element_annotation_stale() {
        let dir = tempfile::tempdir().unwrap();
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
            .store_root = Some(dir.path().to_path_buf());
        app.world_mut()
            .insert_resource(ActiveAnnotationSpace("stale-dom".to_string()));
        app.update();

        app.world_mut().trigger(UiEvent {
            page: Entity::PLACEHOLDER,
            payload: AnnotationCreateRequest {
                anchor: AnnotationAnchor::BrowserElement {
                    url: "http://127.0.0.1:4173/dashboard".into(),
                    title: "Dashboard".into(),
                    css_selector: "[data-vmux-ref='7']".into(),
                    dom_path: "button \"Deploy now\"".into(),
                    role: "button".into(),
                    accessible_name: "Deploy now".into(),
                    text_excerpt: "Deploy now".into(),
                    region: VisualRegion::default(),
                },
                body: "Increase CTA contrast".into(),
            },
        });
        app.update();

        let snapshot = serde_json::json!({
            "url": "http://127.0.0.1:4173/dashboard",
            "viewport": { "width": 1000, "height": 800 },
            "nodes": [
                { "ref": 12, "role": "button", "name": "Ship release", "bbox": [400, 300, 120, 40], "inViewport": true }
            ]
        })
        .to_string();
        app.world_mut().write_message(BrowserSnapshotResponse {
            request_id: [9; 16],
            result: Ok(snapshot),
        });
        app.update();

        let mut q = app.world_mut().query::<&AnnotationRecord>();
        let rec = q.single(app.world()).unwrap();
        assert_eq!(rec.item.status, AnnotationStatus::Stale);
    }

    #[test]
    fn file_reconciler_marks_diff_annotation_stale_when_code_changes() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("router.rs");
        vmux_path::AtomicFile::write_with_mode(
            &file,
            b"fn retry() {\n    let delay = base << shift;\n}\n",
            0o644,
        )
        .unwrap();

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
            .store_root = Some(dir.path().to_path_buf());
        app.world_mut()
            .insert_resource(ActiveAnnotationSpace("stale-file".to_string()));
        app.update();

        app.world_mut().trigger(UiEvent {
            page: Entity::PLACEHOLDER,
            payload: AnnotationCreateRequest {
                anchor: AnnotationAnchor::DiffLine {
                    repo_root: dir.path().to_string_lossy().into_owned(),
                    file_path: "router.rs".into(),
                    side: AnnotationDiffSide::Right,
                    start_line: 2,
                    end_line: 2,
                    hunk_header: String::new(),
                    code_excerpt: "let delay = base << shift;".into(),
                },
                body: "Cap backoff".into(),
            },
        });
        app.update();

        app.world_mut().trigger(UiEvent {
            page: Entity::PLACEHOLDER,
            payload: AnnotationReconcileRequest,
        });
        app.update();
        {
            let mut q = app.world_mut().query::<&AnnotationRecord>();
            assert_eq!(
                q.single(app.world()).unwrap().item.status,
                AnnotationStatus::Open
            );
        }

        vmux_path::AtomicFile::write_with_mode(
            &file,
            b"fn retry() {\n    let delay = base.min(max_backoff);\n}\n",
            0o644,
        )
        .unwrap();
        app.world_mut().trigger(UiEvent {
            page: Entity::PLACEHOLDER,
            payload: AnnotationReconcileRequest,
        });
        app.update();
        {
            let mut q = app.world_mut().query::<&AnnotationRecord>();
            assert_eq!(
                q.single(app.world()).unwrap().item.status,
                AnnotationStatus::Stale
            );
        }
    }
}
