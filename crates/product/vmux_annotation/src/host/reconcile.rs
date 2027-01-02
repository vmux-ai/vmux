use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use bevy_app::prelude::{App, Plugin, Update};
use bevy_ecs::prelude::{
    IntoScheduleConfigs, On, Populated, PopulatedMessageReader, Query, Single,
};
use serde_json::Value;
use vmux_api::annotation::{
    AnnotationAnchor, AnnotationDiffSide, AnnotationReconcileRequest, AnnotationStatus,
    AnnotationTrayToggleRequest,
};
use vmux_contract::browser::BrowserSnapshotResponse;
use vmux_ecs::UiEvent;
use vmux_path::BoundedRegular;

use super::AnnotationSet;
use super::store::{AnnotationRecord, AnnotationState, WallTimestamp};

const MAX_RECONCILE_FILE_BYTES: u64 = 2 * 1024 * 1024;
const LINE_TOLERANCE: usize = 2;

pub(super) struct ReconcilePlugin;

impl Plugin for ReconcilePlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(on_request)
            .add_observer(on_tray_open)
            .add_systems(Update, browser_snapshots.in_set(AnnotationSet::Sync));
    }
}

struct FileAnchorVerifier<'a>(&'a AnnotationAnchor);

impl From<FileAnchorVerifier<'_>> for bool {
    fn from(verifier: FileAnchorVerifier<'_>) -> Self {
        let (path, start_line, end_line, excerpt) = match verifier.0 {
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
        let raw = match String::try_from(BoundedRegular(path.as_ref(), MAX_RECONCILE_FILE_BYTES)) {
            Ok(content) => content,
            Err(error) if error.kind() == ErrorKind::NotFound => return true,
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
    mut responses: PopulatedMessageReader<BrowserSnapshotResponse>,
    mut records: Populated<&mut AnnotationRecord>,
    mut state: Single<&mut AnnotationState>,
) {
    let now = u64::from(WallTimestamp(SystemTime::now()));
    for response in responses.read() {
        let Ok(raw_json) = &response.result else {
            continue;
        };
        let Ok(parsed) = serde_json::from_str::<Value>(raw_json) else {
            continue;
        };
        let Some(snapshot_url) = parsed.get("url").and_then(Value::as_str) else {
            continue;
        };
        let nodes = parsed.get("nodes").and_then(Value::as_array);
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
            let contained = match nodes {
                None => true,
                Some(nodes) => {
                    let expected_ref = css_selector
                        .strip_prefix("[data-vmux-ref='")
                        .and_then(|rest| rest.strip_suffix("']"))
                        .and_then(|digits| digits.parse::<u64>().ok());
                    let expected_role = role.trim().to_ascii_lowercase();
                    let expected_name = accessible_name.trim().to_ascii_lowercase();
                    let mut found = false;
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
                                found = true;
                                break;
                            }
                        } else if let Some(ref_id) = expected_ref
                            && node.get("ref").and_then(Value::as_u64) == Some(ref_id)
                            && (expected_role.is_empty() || node_role == expected_role)
                        {
                            found = true;
                            break;
                        }
                    }
                    found
                }
            };
            if !contained {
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
    let now = u64::from(WallTimestamp(SystemTime::now()));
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
        if bool::from(FileAnchorVerifier(&record.item.anchor)) {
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
    let now = u64::from(WallTimestamp(SystemTime::now()));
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
        if bool::from(FileAnchorVerifier(&record.item.anchor)) {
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
    use bevy_ecs::prelude::Entity;
    use vmux_api::annotation::{AnnotationCreateRequest, VisualRegion};

    #[test]
    fn browser_snapshot_marks_missing_element_annotation_stale() {
        let (mut app, _dir) = super::super::test_app("vmux-ann-stale-dom", "stale-dom");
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
        let (mut app, dir) = super::super::test_app("vmux-ann-stale-file", "stale-file");
        let file = dir.path().join("router.rs");
        vmux_path::AtomicPublication::from((
            file.as_ref(),
            b"fn retry() {\n    let delay = base << shift;\n}\n".as_slice(),
            0o644,
        ))
        .result
        .unwrap();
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

        vmux_path::AtomicPublication::from((
            file.as_ref(),
            b"fn retry() {\n    let delay = base.min(max_backoff);\n}\n".as_slice(),
            0o644,
        ))
        .result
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
