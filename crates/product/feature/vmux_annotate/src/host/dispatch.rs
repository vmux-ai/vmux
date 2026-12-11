use std::time::SystemTime;

use bevy::prelude::{App, Commands, On, Plugin, Query, ResMut};
use bevy_cef::prelude::UiInput;
use vmux_api::annotate::{
    AnnotationAnchor, AnnotationDiffSide, AnnotationDispatchSessionRequest, AnnotationItem,
    AnnotationStatus, VisualRegion,
};
use vmux_api::command_bar::PromptRequest;

use super::store::{AnnotationRecord, AnnotationState, WallTimestamp};

pub(super) struct DispatchPlugin;

impl Plugin for DispatchPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(on_dispatch_session);
    }
}

pub(super) struct AnnotationPromptFormatter<'a>(pub(super) &'a [AnnotationItem]);

impl AnnotationPromptFormatter<'_> {
    pub(super) fn format(&self, extra_instruction: Option<&str>) -> String {
        let mut out = String::from("Address the following user annotations:\n");
        for item in self.0 {
            let anchor = AnchorPromptView(&item.anchor);
            out.push_str(&format!(
                "\n{}. [{}] {}\n",
                item.number,
                anchor.label(),
                item.body
            ));
            anchor.append_details(&mut out);
        }
        if let Some(extra) = extra_instruction.map(str::trim).filter(|s| !s.is_empty()) {
            out.push_str("\nAdditional context:\n");
            out.push_str(extra);
            out.push('\n');
        }
        out
    }
}

struct AnchorPromptView<'a>(&'a AnnotationAnchor);

impl AnchorPromptView<'_> {
    fn label(&self) -> String {
        match self.0 {
            AnnotationAnchor::VisualRegion {
                url,
                page_kind,
                region,
                ..
            } => {
                let kind = if page_kind.is_empty() {
                    "page"
                } else {
                    page_kind.as_str()
                };
                format!("{kind} · {url} · {}", RegionLabel(region).format())
            }
            AnnotationAnchor::ImageRegion {
                file_path, region, ..
            } => format!("image · {file_path} · {}", RegionLabel(region).format()),
            AnnotationAnchor::BrowserElement {
                url,
                css_selector,
                region,
                ..
            } => format!(
                "{url} · `{css_selector}` · {}",
                RegionLabel(region).format()
            ),
            AnnotationAnchor::DiffLine {
                file_path,
                side,
                start_line,
                end_line,
                ..
            } => {
                let side_str = match side {
                    AnnotationDiffSide::Left => "LEFT",
                    AnnotationDiffSide::Right => "RIGHT",
                };
                if start_line == end_line {
                    format!("diff · {file_path}:{start_line} ({side_str})")
                } else {
                    format!("diff · {file_path}:{start_line}-{end_line} ({side_str})")
                }
            }
            AnnotationAnchor::CodeRange {
                file_path,
                start_line,
                end_line,
                ..
            } => {
                if start_line == end_line {
                    format!("code · {file_path}:{start_line}")
                } else {
                    format!("code · {file_path}:{start_line}-{end_line}")
                }
            }
        }
    }

    fn append_details(&self, out: &mut String) {
        match self.0 {
            AnnotationAnchor::BrowserElement {
                role,
                accessible_name,
                text_excerpt,
                ..
            } => {
                if !role.is_empty() || !accessible_name.is_empty() {
                    out.push_str(&format!("   - Element: {role} \"{accessible_name}\"\n"));
                }
                if !text_excerpt.is_empty() {
                    out.push_str(&format!("   - Excerpt: {text_excerpt}\n"));
                }
            }
            AnnotationAnchor::DiffLine {
                hunk_header,
                code_excerpt,
                ..
            } => {
                if !hunk_header.is_empty() {
                    out.push_str(&format!("   - Hunk: `{hunk_header}`\n"));
                }
                if !code_excerpt.is_empty() {
                    out.push_str(&format!("   - Code: `{code_excerpt}`\n"));
                }
            }
            AnnotationAnchor::CodeRange {
                symbol,
                code_excerpt,
                ..
            } => {
                if let Some(sym) = symbol.as_deref().filter(|s| !s.is_empty()) {
                    out.push_str(&format!("   - Symbol: `{sym}`\n"));
                }
                if !code_excerpt.is_empty() {
                    out.push_str(&format!("   - Code: `{code_excerpt}`\n"));
                }
            }
            AnnotationAnchor::VisualRegion { .. } | AnnotationAnchor::ImageRegion { .. } => {}
        }
    }
}

struct RegionLabel<'a>(&'a VisualRegion);

impl RegionLabel<'_> {
    fn format(self) -> String {
        let x = f32::from(self.0.x_bp) / 100.0;
        let y = f32::from(self.0.y_bp) / 100.0;
        if self.0.width_bp == 0 && self.0.height_bp == 0 {
            format!("pin ({x:.1}%, {y:.1}%)")
        } else {
            let w = f32::from(self.0.width_bp) / 100.0;
            let h = f32::from(self.0.height_bp) / 100.0;
            format!("box ({x:.1}%, {y:.1}%, {w:.1}%×{h:.1}%)")
        }
    }
}

fn on_dispatch_session(
    trigger: On<UiInput<AnnotationDispatchSessionRequest>>,
    mut records: Query<&mut AnnotationRecord>,
    mut state: ResMut<AnnotationState>,
    mut commands: Commands,
) {
    let req = &trigger.event().payload;
    let now = WallTimestamp(SystemTime::now()).secs();
    let mut selected = Vec::new();
    for mut record in &mut records {
        if record.item.space_id != state.active_space_id {
            continue;
        }
        let wanted = if req.ids.is_empty() {
            record.item.status == AnnotationStatus::Open
        } else {
            req.ids.contains(&record.item.id)
        };
        if wanted {
            record.item.status = AnnotationStatus::Dispatched;
            record.item.updated_at_secs = now;
            selected.push(record.item.clone());
        }
    }
    if selected.is_empty() {
        return;
    }
    selected.sort_by_key(|item| item.number);
    let target_url = selected.first().and_then(|item| match &item.anchor {
        AnnotationAnchor::VisualRegion { url, .. }
        | AnnotationAnchor::BrowserElement { url, .. }
            if !url.is_empty() =>
        {
            Some(url.clone())
        }
        _ => None,
    });
    let prompt = AnnotationPromptFormatter(&selected).format(req.extra_instruction.as_deref());
    state.mode_active = false;
    state.tray_open = false;
    state.drag_origin = None;
    state.draft = None;
    state.dirty_store = true;
    state.dirty_ui = true;
    commands.trigger(UiInput {
        webview: trigger.event().webview,
        payload: PromptRequest {
            text: prompt,
            target_url,
            attachments: Vec::new(),
        },
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ActiveAnnotationSpace;
    use bevy::prelude::Entity;
    use vmux_api::annotate::AnnotationCreateRequest;

    #[derive(bevy::prelude::Resource, Default)]
    struct CapturedPrompts(Vec<PromptRequest>);

    fn capture_prompt(trigger: On<UiInput<PromptRequest>>, mut captured: ResMut<CapturedPrompts>) {
        captured.0.push(trigger.event().payload.clone());
    }

    #[test]
    fn dispatch_formats_mixed_annotations_into_session_prompt_and_marks_dispatched() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new();
        app.add_plugins((bevy::prelude::MinimalPlugins, crate::AnnotatePlugin))
            .init_resource::<CapturedPrompts>()
            .add_observer(capture_prompt);
        app.world_mut().resource_mut::<AnnotationState>().store_root =
            Some(dir.path().to_path_buf());
        app.world_mut()
            .insert_resource(ActiveAnnotationSpace("pr-space".to_string()));
        app.update();

        app.world_mut().trigger(UiInput {
            webview: Entity::PLACEHOLDER,
            payload: AnnotationCreateRequest {
                anchor: AnnotationAnchor::VisualRegion {
                    url: "http://127.0.0.1:4173/".into(),
                    title: "Preview".into(),
                    page_kind: "browser".into(),
                    region: VisualRegion {
                        x_bp: 1000,
                        y_bp: 2000,
                        width_bp: 2500,
                        height_bp: 1500,
                        crop_path: None,
                        context_path: None,
                    },
                },
                body: "Increase button contrast".into(),
            },
        });
        app.world_mut().trigger(UiInput {
            webview: Entity::PLACEHOLDER,
            payload: AnnotationCreateRequest {
                anchor: AnnotationAnchor::DiffLine {
                    repo_root: "/repo".into(),
                    file_path: "src/header.rs".into(),
                    side: AnnotationDiffSide::Right,
                    start_line: 182,
                    end_line: 182,
                    hunk_header: "@@ -180,4 +180,5 @@".into(),
                    code_excerpt: "bg-chrome-surface".into(),
                },
                body: "Use frosted token here".into(),
            },
        });
        app.update();

        app.world_mut().trigger(UiInput {
            webview: Entity::PLACEHOLDER,
            payload: AnnotationDispatchSessionRequest {
                ids: Vec::new(),
                extra_instruction: Some("Run tests after fixing".into()),
            },
        });
        app.update();

        let captured = &app.world().resource::<CapturedPrompts>().0;
        assert_eq!(captured.len(), 1);
        assert_eq!(
            captured[0].target_url.as_deref(),
            Some("http://127.0.0.1:4173/")
        );
        assert!(captured[0].text.contains("Increase button contrast"));
        assert!(captured[0].text.contains("src/header.rs:182 (RIGHT)"));
        assert!(captured[0].text.contains("Run tests after fixing"));

        let mut q = app.world_mut().query::<&AnnotationRecord>();
        assert!(
            q.iter(app.world())
                .all(|rec| rec.item.status == AnnotationStatus::Dispatched)
        );
    }
}
