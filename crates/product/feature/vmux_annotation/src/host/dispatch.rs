use std::time::SystemTime;

use bevy_app::prelude::{App, Plugin};
use bevy_ecs::prelude::{Commands, On, Query, Single};
use vmux_api::annotation::{
    AnnotationAnchor, AnnotationDiffSide, AnnotationDispatchSessionRequest, AnnotationItem,
    AnnotationJumpRequest, AnnotationStatus, VisualRegion,
};
use vmux_api::command_bar::{OpenRequest, PromptRequest};
use vmux_api::prompt_media::ChatSubmitAttachment;
use vmux_ecs::UiEvent;

use super::store::{AnnotationRecord, AnnotationState, WallTimestamp};

pub(super) struct DispatchPlugin;

impl Plugin for DispatchPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(on_session).add_observer(on_jump);
    }
}

pub(super) struct AnnotationPromptFormatter<'a>(pub(super) &'a [AnnotationItem]);

impl AnnotationPromptFormatter<'_> {
    pub(super) fn format(&self, extra_instruction: Option<&str>) -> String {
        let mut out = String::from("Address the following user annotations:\n");
        for item in self.0 {
            out.push_str(&format!(
                "\n{}. [{}] {}\n",
                item.number,
                AnchorPromptView(&item.anchor).label(),
                item.body
            ));
            AnchorDetails(&item.anchor).append(&mut out);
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
                let span = if start_line == end_line {
                    format!("{start_line}")
                } else {
                    format!("{start_line}-{end_line}")
                };
                format!("diff · {file_path}:{span} ({side_str})")
            }
            AnnotationAnchor::CodeRange {
                file_path,
                start_line,
                end_line,
                ..
            } => {
                let span = if start_line == end_line {
                    format!("{start_line}")
                } else {
                    format!("{start_line}-{end_line}")
                };
                format!("code · {file_path}:{span}")
            }
        }
    }
}

struct AnchorDetails<'a>(&'a AnnotationAnchor);

impl AnchorDetails<'_> {
    fn append(&self, out: &mut String) {
        match self.0 {
            AnnotationAnchor::BrowserElement {
                role,
                accessible_name,
                text_excerpt,
                region,
                ..
            } => {
                if !role.is_empty() || !accessible_name.is_empty() {
                    out.push_str(&format!("   - Element: {role} \"{accessible_name}\"\n"));
                }
                if !text_excerpt.is_empty() {
                    out.push_str(&format!("   - Excerpt: {text_excerpt}\n"));
                }
                if let Some(path) = region.crop_path.as_deref().filter(|s| !s.is_empty()) {
                    out.push_str(&format!("   - Crop: {path}\n"));
                }
                if let Some(path) = region.context_path.as_deref().filter(|s| !s.is_empty()) {
                    out.push_str(&format!("   - Context: {path}\n"));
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
            AnnotationAnchor::VisualRegion { region, .. }
            | AnnotationAnchor::ImageRegion { region, .. } => {
                if let Some(path) = region.crop_path.as_deref().filter(|s| !s.is_empty()) {
                    out.push_str(&format!("   - Crop: {path}\n"));
                }
                if let Some(path) = region.context_path.as_deref().filter(|s| !s.is_empty()) {
                    out.push_str(&format!("   - Context: {path}\n"));
                }
            }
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

fn on_session(
    trigger: On<UiEvent<AnnotationDispatchSessionRequest>>,
    mut records: Query<&mut AnnotationRecord>,
    mut state: Single<&mut AnnotationState>,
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
    let mut attachments = Vec::<ChatSubmitAttachment>::new();
    for item in &selected {
        let region = match &item.anchor {
            AnnotationAnchor::VisualRegion { region, .. }
            | AnnotationAnchor::ImageRegion { region, .. }
            | AnnotationAnchor::BrowserElement { region, .. } => Some(region),
            AnnotationAnchor::DiffLine { .. } | AnnotationAnchor::CodeRange { .. } => None,
        };
        let Some(region) = region else {
            continue;
        };
        for maybe_path in [region.crop_path.as_deref(), region.context_path.as_deref()] {
            let Some(path) = maybe_path.filter(|s| !s.is_empty()) else {
                continue;
            };
            if attachments.iter().any(|existing| existing.path == path) {
                continue;
            }
            let name = path
                .rsplit('/')
                .next()
                .filter(|s| !s.is_empty())
                .unwrap_or("annotation-crop.png")
                .to_string();
            attachments.push(ChatSubmitAttachment {
                path: path.to_string(),
                name,
                mime_type: "image/png".to_string(),
                size: 0,
            });
        }
    }
    let prompt = AnnotationPromptFormatter(&selected).format(req.extra_instruction.as_deref());
    state.mode_active = false;
    state.tray_open = false;
    state.drag_origin = None;
    state.drag_preview = None;
    state.hover_target = None;
    state.draft = None;
    state.dirty_store = true;
    state.dirty_ui = true;
    commands.trigger(UiEvent {
        page: trigger.event().page,
        payload: PromptRequest {
            text: prompt,
            target_url,
            attachments,
        },
    });
}

fn on_jump(
    trigger: On<UiEvent<AnnotationJumpRequest>>,
    records: Query<&AnnotationRecord>,
    mut state: Single<&mut AnnotationState>,
    mut commands: Commands,
) {
    let target_id = &trigger.event().payload.id;
    let Some(record) = records.iter().find(|rec| rec.item.id == *target_id) else {
        return;
    };
    let Some(target) = Option::<String>::from(JumpTarget(&record.item.anchor))
        .filter(|value| !value.trim().is_empty())
    else {
        return;
    };
    state.tray_open = false;
    state.dirty_ui = true;
    commands.trigger(UiEvent {
        page: trigger.event().page,
        payload: OpenRequest {
            value: target,
            open: None,
        },
    });
}

struct JumpTarget<'a>(&'a AnnotationAnchor);

impl From<JumpTarget<'_>> for Option<String> {
    fn from(target: JumpTarget<'_>) -> Self {
        let file_path = match target.0 {
            AnnotationAnchor::VisualRegion { url, .. }
            | AnnotationAnchor::BrowserElement { url, .. } => return Some(url.clone()),
            AnnotationAnchor::ImageRegion { file_path, .. }
            | AnnotationAnchor::CodeRange { file_path, .. } => file_path.as_str(),
            AnnotationAnchor::DiffLine {
                repo_root,
                file_path,
                ..
            } => {
                if !repo_root.is_empty() {
                    let raw = repo_root.trim();
                    if raw.is_empty() {
                        return None;
                    }
                    let file_url = url::Url::from_file_path(raw).ok()?;
                    return Some(format!("git://{}", file_url.path()));
                }
                file_path.as_str()
            }
        };
        let raw = file_path.trim();
        if raw.is_empty() {
            return None;
        }
        if let Some(stripped) = raw.strip_prefix("file://") {
            if !raw.chars().any(char::is_whitespace) && url::Url::parse(raw).is_ok() {
                return Some(raw.to_string());
            }
            return url::Url::from_file_path(stripped).ok().map(String::from);
        }
        url::Url::from_file_path(raw).ok().map(String::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ActiveAnnotationSpace;
    use bevy_ecs::prelude::Entity;
    use vmux_api::annotation::AnnotationCreateRequest;

    #[derive(bevy_ecs::prelude::Resource, Default)]
    struct CapturedPrompts(Vec<PromptRequest>);

    fn capture_prompt(
        trigger: On<UiEvent<PromptRequest>>,
        mut captured: bevy_ecs::prelude::ResMut<CapturedPrompts>,
    ) {
        captured.0.push(trigger.event().payload.clone());
    }

    #[test]
    fn encode_jump_urls_percent_encodes_spaces_for_file_and_git_paths() {
        let code_anchor = |file_path: &str| AnnotationAnchor::CodeRange {
            file_path: file_path.into(),
            start_line: 1,
            end_line: 1,
            symbol: None,
            code_excerpt: String::new(),
        };
        let git_anchor = AnnotationAnchor::DiffLine {
            repo_root: "/Users/me/My Project".into(),
            file_path: "src/main.rs".into(),
            side: AnnotationDiffSide::Right,
            start_line: 1,
            end_line: 1,
            hunk_header: String::new(),
            code_excerpt: String::new(),
        };
        assert_eq!(
            Option::<String>::from(JumpTarget(&code_anchor("/Users/me/My Project/src/main.rs")))
                .as_deref(),
            Some("file:///Users/me/My%20Project/src/main.rs")
        );
        assert_eq!(
            Option::<String>::from(JumpTarget(&code_anchor(
                "file:///Users/me/My Project/src/main.rs"
            )))
            .as_deref(),
            Some("file:///Users/me/My%20Project/src/main.rs")
        );
        assert_eq!(
            Option::<String>::from(JumpTarget(&git_anchor)).as_deref(),
            Some("git:///Users/me/My%20Project")
        );
        assert_eq!(
            Option::<String>::from(JumpTarget(&code_anchor("relative/path.rs"))),
            None
        );
    }

    #[test]
    fn dispatch_formats_mixed_annotations_into_session_prompt_and_marks_dispatched() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            vmux_ecs::UiIpcPlugin,
            vmux_feature::RegistryPlugin,
            crate::AnnotationPlugin,
        ))
        .init_resource::<CapturedPrompts>()
        .add_observer(capture_prompt);
        app.world_mut()
            .query::<&mut AnnotationState>()
            .single_mut(app.world_mut())
            .unwrap()
            .store_root = Some(dir.path().to_path_buf());
        app.world_mut()
            .insert_resource(ActiveAnnotationSpace("pr-space".to_string()));
        app.update();

        app.world_mut().trigger(UiEvent {
            page: Entity::PLACEHOLDER,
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
                        crop_path: Some("/tmp/crops/ann-1.png".into()),
                        context_path: None,
                    },
                },
                body: "Increase button contrast".into(),
            },
        });
        app.world_mut().trigger(UiEvent {
            page: Entity::PLACEHOLDER,
            payload: AnnotationCreateRequest {
                anchor: AnnotationAnchor::DiffLine {
                    repo_root: "/repo".into(),
                    file_path: "src/header.rs".into(),
                    side: AnnotationDiffSide::Right,
                    start_line: 182,
                    end_line: 182,
                    hunk_header: "@@ -180,4 +180,5 @@".into(),
                    code_excerpt: "bg-glass".into(),
                },
                body: "Use frosted token here".into(),
            },
        });
        app.update();

        app.world_mut().trigger(UiEvent {
            page: Entity::PLACEHOLDER,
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
        assert!(captured[0].text.contains("/tmp/crops/ann-1.png"));
        assert_eq!(captured[0].attachments.len(), 1);
        assert_eq!(captured[0].attachments[0].path, "/tmp/crops/ann-1.png");
        assert_eq!(captured[0].attachments[0].mime_type, "image/png");

        let mut q = app.world_mut().query::<&AnnotationRecord>();
        assert!(
            q.iter(app.world())
                .all(|rec| rec.item.status == AnnotationStatus::Dispatched)
        );
    }

    #[derive(bevy_ecs::prelude::Resource, Default)]
    struct CapturedOpens(Vec<OpenRequest>);

    fn capture_open(
        trigger: On<UiEvent<OpenRequest>>,
        mut captured: bevy_ecs::prelude::ResMut<CapturedOpens>,
    ) {
        captured.0.push(trigger.event().payload.clone());
    }

    #[test]
    fn jump_request_emits_open_request_for_diff_and_code_anchors() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            vmux_ecs::UiIpcPlugin,
            vmux_feature::RegistryPlugin,
            crate::AnnotationPlugin,
        ))
        .init_resource::<CapturedOpens>()
        .add_observer(capture_open);
        app.world_mut()
            .query::<&mut AnnotationState>()
            .single_mut(app.world_mut())
            .unwrap()
            .store_root = Some(dir.path().to_path_buf());
        app.world_mut()
            .insert_resource(ActiveAnnotationSpace("jump-space".to_string()));
        app.update();

        app.world_mut().trigger(UiEvent {
            page: Entity::PLACEHOLDER,
            payload: AnnotationCreateRequest {
                anchor: AnnotationAnchor::CodeRange {
                    file_path: "/work/src/router.rs".into(),
                    start_line: 18,
                    end_line: 22,
                    symbol: None,
                    code_excerpt: String::new(),
                },
                body: "Simplify backoff".into(),
            },
        });
        app.world_mut().trigger(UiEvent {
            page: Entity::PLACEHOLDER,
            payload: AnnotationCreateRequest {
                anchor: AnnotationAnchor::DiffLine {
                    repo_root: "/work".into(),
                    file_path: "src/cache.rs".into(),
                    side: AnnotationDiffSide::Right,
                    start_line: 10,
                    end_line: 10,
                    hunk_header: String::new(),
                    code_excerpt: String::new(),
                },
                body: "Check capacity".into(),
            },
        });
        app.update();

        let ids: Vec<String> = {
            let mut q = app.world_mut().query::<&AnnotationRecord>();
            let mut list: Vec<_> = q
                .iter(app.world())
                .map(|r| (r.item.number, r.item.id.clone()))
                .collect();
            list.sort_by_key(|(n, _)| *n);
            list.into_iter().map(|(_, id)| id).collect()
        };
        for id in ids {
            app.world_mut().trigger(UiEvent {
                page: Entity::PLACEHOLDER,
                payload: AnnotationJumpRequest { id },
            });
        }
        app.update();

        let opens = &app.world().resource::<CapturedOpens>().0;
        assert_eq!(opens.len(), 2);
        assert_eq!(opens[0].value, "file:///work/src/router.rs");
        assert_eq!(opens[1].value, "git:///work");
    }
}
