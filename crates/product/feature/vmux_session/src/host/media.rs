use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_tasks::{IoTaskPool, Task};
use std::path::PathBuf;

use attachments::AttachmentsPlugin;
pub use attachments::ChatAttachmentHydrationRequest;
pub(crate) use hydration::AttachmentMedia;
use hydration::AttachmentTasks;
#[cfg(test)]
use hydration::ChatAttachmentTask;
use search::ComposerFileQuery;

#[cfg(test)]
use super::session::ChatAttachmentProjection;
use super::session::{ChatMediaProjection, SessionView, SessionViews};
use crate as vmux_session;
use crate::driver::media::MediaFsIo;
use crate::event::{
    ChatAttachPaths, ChatMediaEntries, ChatMediaListRequest, ChatMediaQueryRequest, ChatPasteMedia,
    ChatPickFiles, ChatRemoveAttachment,
};
#[cfg(test)]
use crate::event::{
    ChatAttachment, ChatAttachments, ChatItem, ChatMediaEntry, ChatSnapshot, ChatTranscriptState,
};
use vmux_ecs::{Cwd, OperationBundle, OperationState, OperationTarget};
use vmux_window::dialog::{FilePickRequest, FilePickResult, NativeDialogPlugin, NativeDialogSet};

pub(crate) mod attachments;
pub(crate) mod hydration;
pub(crate) mod search;

pub struct ChatMediaPlugin;

impl Plugin for ChatMediaPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            NativeDialogPlugin,
            vmux_ecs::UiIpcEventPlugin::<(
                ChatPickFiles,
                ChatPasteMedia,
                ChatMediaQueryRequest,
                ChatMediaListRequest,
                ChatAttachPaths,
                ChatRemoveAttachment,
            )>::default(),
            AttachmentsPlugin,
        ))
        .add_observer(pick_files)
        .add_observer(paste)
        .add_observer(query_request)
        .add_observer(query)
        .add_observer(list_request)
        .add_systems(
            Update,
            (
                finish_pick_files.after(NativeDialogSet::Collect),
                drain_list_tasks,
                drain_preview_tasks,
            ),
        );
    }
}

#[derive(Component)]
struct PendingFilePick {
    webview: Entity,
}

#[derive(Component)]
struct ChatMediaListTask {
    webview: Entity,
    task: Task<ChatMediaEntries>,
}

#[derive(Component)]
struct ChatMediaPreviewTask {
    webview: Entity,
    task: Task<ChatMediaEntries>,
}

#[derive(EntityEvent)]
pub struct ChatMediaQuery {
    #[event_target]
    webview: Entity,
    query: Option<String>,
}

impl ChatMediaQuery {
    pub fn new(webview: Entity, query: Option<String>) -> Self {
        Self { webview, query }
    }
}

struct ChatMediaProjectionMut<'a>(&'a mut ChatMediaProjection);

impl ChatMediaProjectionMut<'_> {
    fn start(&mut self, query: Option<String>) -> Option<(u64, String)> {
        self.0.0.request_id = self.0.0.request_id.wrapping_add(1).max(1);
        let Some(query) = query else {
            self.0.0.query.clear();
            self.0.0.entries.clear();
            self.0.0.loading = false;
            return None;
        };
        self.0.0.query.clone_from(&query);
        self.0.0.loading = self.0.0.entries.is_empty();
        Some((self.0.0.request_id, query))
    }

    fn finish(&mut self, entries: &ChatMediaEntries) -> bool {
        if self.0.0.request_id != entries.request_id || self.0.0.query != entries.query {
            return false;
        }
        self.0.0.entries.clone_from(&entries.entries);
        self.0.0.loading = false;
        true
    }
}

fn list_request(
    trigger: On<vmux_ecs::UiEvent<ChatMediaListRequest>>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    let request = trigger.event().payload.clone();
    let waker = wake.as_deref().map(|wake| wake.0.clone());
    let task = IoTaskPool::get().spawn(async move {
        let entries = MediaFsIo::chat_media_entries(request.request_id, request.query);
        if let Some(waker) = waker {
            waker.wake();
        }
        entries
    });
    commands.spawn(ChatMediaListTask {
        webview: trigger.event().page,
        task,
    });
}

fn query_request(trigger: On<vmux_ecs::UiEvent<ChatMediaQueryRequest>>, mut commands: Commands) {
    commands.trigger(ChatMediaQuery::new(
        trigger.event().page,
        Some(trigger.event().payload.query.clone()),
    ));
}

fn query(
    trigger: On<ChatMediaQuery>,
    mut projections: Query<&mut ChatMediaProjection, With<SessionView>>,
    views: SessionViews,
    sessions: Query<&Cwd>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    let webview = trigger.event_target();
    let Ok(mut projection) = projections.get_mut(webview) else {
        return;
    };
    let query = trigger.event().query.clone();
    let request = ChatMediaProjectionMut(&mut projection).start(query);
    commands.trigger(
        vmux_ecs::UiStateWrite::<vmux_session::state::ChatUiState>::from_event(
            webview,
            &projection.0,
        ),
    );
    let Some((request_id, query)) = request else {
        return;
    };
    let Some(root) = views
        .session(webview)
        .and_then(|session| sessions.get(session).ok())
        .map(|cwd| cwd.0.clone())
    else {
        projection.0.loading = false;
        commands.trigger(
            vmux_ecs::UiStateWrite::<vmux_session::state::ChatUiState>::from_event(
                webview,
                &projection.0,
            ),
        );
        return;
    };
    let wake = vmux_ecs::JobWakeOps::optional_waker(wake.as_deref());
    let task = IoTaskPool::get().spawn(async move {
        let result = ComposerFileQuery::new(root, query).search(request_id);
        if let Some(wake) = wake {
            wake.wake();
        }
        result
    });
    commands.spawn(ChatMediaListTask { webview, task });
}

fn pick_files(trigger: On<vmux_ecs::UiEvent<ChatPickFiles>>, mut commands: Commands) {
    let webview = trigger.event().page;
    let mut request = FilePickRequest::default().multiple(true);
    if let Some(home) = std::env::var_os("HOME") {
        request = request.in_directory(PathBuf::from(home));
    }
    commands.spawn((
        OperationBundle::named("session.pick_files"),
        OperationTarget::new(webview),
        PendingFilePick { webview },
        request,
    ));
}

fn finish_pick_files(
    picks: Query<(
        Entity,
        &PendingFilePick,
        Option<&FilePickResult>,
        &OperationState,
    )>,
    mut tasks: AttachmentTasks,
    mut commands: Commands,
) {
    for (entity, pick, result, state) in &picks {
        if let Some(result) = result {
            if !result.0.is_empty() {
                tasks.selected(pick.webview, result.0.clone());
            }
            commands.entity(entity).despawn();
            continue;
        }
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).despawn();
        }
    }
}

fn paste(trigger: On<vmux_ecs::UiEvent<ChatPasteMedia>>, mut tasks: AttachmentTasks) {
    let Some(path) = MediaFsIo::clipboard_image_path() else {
        return;
    };
    tasks.selected(trigger.event().page, vec![path]);
}

fn drain_list_tasks(
    mut tasks: Query<(Entity, &mut ChatMediaListTask)>,
    mut projections: Query<&mut ChatMediaProjection, With<SessionView>>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    for (entity, mut pending) in &mut tasks {
        let Some(entries) = vmux_ecs::TaskPoll(wake.as_deref()).poll(&mut pending.task) else {
            continue;
        };
        if let Ok(mut projection) = projections.get_mut(pending.webview) {
            if !ChatMediaProjectionMut(&mut projection).finish(&entries) {
                commands.entity(entity).despawn();
                continue;
            }
            commands.trigger(
                vmux_ecs::UiStateWrite::<vmux_session::state::ChatUiState>::from_event(
                    pending.webview,
                    &projection.0,
                ),
            );
        } else {
            commands.trigger(vmux_ecs::UiStateWrite::<
                vmux_api::command_bar::CommandBarUiState,
            >::from_event(pending.webview, &entries));
        }
        if entries
            .entries
            .iter()
            .any(|entry| !entry.is_dir && entry.mime_type.starts_with("image/"))
        {
            let wake = vmux_ecs::JobWakeOps::optional_waker(wake.as_deref());
            let task = IoTaskPool::get().spawn(async move {
                let result = MediaFsIo::chat_media_previews(entries);
                if let Some(wake) = wake {
                    wake.wake();
                }
                result
            });
            commands.spawn(ChatMediaPreviewTask {
                webview: pending.webview,
                task,
            });
        }
        commands.entity(entity).despawn();
    }
}

fn drain_preview_tasks(
    mut tasks: Query<(Entity, &mut ChatMediaPreviewTask)>,
    mut projections: Query<&mut ChatMediaProjection, With<SessionView>>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    for (entity, mut pending) in &mut tasks {
        let Some(entries) = vmux_ecs::TaskPoll(wake.as_deref()).poll(&mut pending.task) else {
            continue;
        };
        if let Ok(mut projection) = projections.get_mut(pending.webview) {
            if ChatMediaProjectionMut(&mut projection).finish(&entries) {
                commands.trigger(
                    vmux_ecs::UiStateWrite::<vmux_session::state::ChatUiState>::from_event(
                        pending.webview,
                        &projection.0,
                    ),
                );
            }
        } else {
            commands.trigger(vmux_ecs::UiStateWrite::<
                vmux_api::command_bar::CommandBarUiState,
            >::from_event(pending.webview, &entries));
        }
        commands.entity(entity).despawn();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine;

    #[test]
    fn video_paths_in_user_text_hydrate_without_modifying_the_prompt() {
        let mut projection = ChatAttachmentProjection::default();
        let original = r"inspect /tmp/Screen\ Recording.mov";
        let mut transcript = ChatTranscriptState {
            items: vec![ChatItem::User {
                event_id: String::new(),
                text: original.into(),
                context: None,
                attachments: Vec::new(),
                created_at_ms: 0,
            }],
            ..Default::default()
        };
        let mut snapshot = ChatSnapshot::default();
        assert!(
            hydration::ChatAttachmentProjectionOps(&projection).hydrate_transcript(&mut transcript)
        );
        let paths = hydration::ChatAttachmentProjectionOps(&projection)
            .hydration_paths(&transcript, &snapshot);
        assert_eq!(paths, vec!["/tmp/Screen Recording.mov"]);
        attachments::ChatAttachmentProjectionMut(&mut projection).start_hydration(&paths);
        attachments::ChatAttachmentProjectionMut(&mut projection).finish_hydration(
            &paths,
            &[ChatAttachment {
                path: paths[0].clone(),
                mime_type: "video/mp4".into(),
                media_url: "http://127.0.0.1:12345/video".into(),
                ..Default::default()
            }],
        );
        assert!(
            hydration::ChatAttachmentProjectionOps(&projection).hydrate_transcript(&mut transcript)
        );
        let ChatItem::User {
            text, attachments, ..
        } = &transcript.items[0]
        else {
            panic!();
        };
        assert_eq!(text, original);
        assert_eq!(attachments[0].media_url, "http://127.0.0.1:12345/video");
        assert!(
            !hydration::ChatAttachmentProjectionOps(&projection)
                .hydrate_transcript(&mut transcript)
        );
        hydration::ChatAttachmentProjectionOps(&projection).hydrate_snapshot(&mut snapshot);
        assert!(
            hydration::ChatAttachmentProjectionOps(&projection)
                .hydration_paths(&transcript, &snapshot)
                .is_empty()
        );
    }

    #[test]
    fn media_projection_rejects_stale_results() {
        let mut projection = ChatMediaProjection::default();
        let stale = ChatMediaProjectionMut(&mut projection)
            .start(Some("old".into()))
            .unwrap()
            .0;
        projection.0.entries.push(ChatMediaEntry {
            path: "/repo/old.rs".into(),
            name: "old.rs".into(),
            ..Default::default()
        });
        let current = ChatMediaProjectionMut(&mut projection)
            .start(Some("new".into()))
            .unwrap()
            .0;
        assert_eq!(projection.0.entries[0].name, "old.rs");
        assert!(!projection.0.loading);
        assert!(
            !ChatMediaProjectionMut(&mut projection).finish(&ChatMediaEntries {
                request_id: stale,
                query: "old".into(),
                entries: Vec::new(),
            })
        );
        assert!(!projection.0.loading);
        assert_eq!(projection.0.entries[0].name, "old.rs");
        assert!(
            ChatMediaProjectionMut(&mut projection).finish(&ChatMediaEntries {
                request_id: current,
                query: "new".into(),
                entries: Vec::new(),
            })
        );
        assert!(!projection.0.loading);
    }

    #[test]
    fn project_file_query_lists_source_files_for_bare_and_typed_mentions() {
        let root =
            std::env::temp_dir().join(format!("vmux-composer-file-query-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::create_dir_all(root.join("docs")).unwrap();
        std::fs::write(root.join("src/main.rs"), "fn main() {}").unwrap();
        std::fs::write(root.join("docs/readme.md"), "docs").unwrap();

        let all = ComposerFileQuery::new(root.clone(), String::new()).search(1);
        assert!(all.entries.iter().any(|entry| entry.name == "main.rs"));
        assert!(all.entries.iter().any(|entry| entry.name == "readme.md"));

        let matched = ComposerFileQuery::new(root.clone(), "main".to_string()).search(2);
        assert_eq!(matched.entries[0].name, "main.rs");
        assert_eq!(matched.entries[0].parent, "src");
        assert_eq!(matched.entries[0].display_path(), "src/main.rs");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn closing_the_file_selector_clears_its_projection() {
        let mut projection = ChatMediaProjection::default();
        ChatMediaProjectionMut(&mut projection).start(Some(String::new()));
        assert!(projection.0.loading);

        assert_eq!(ChatMediaProjectionMut(&mut projection).start(None), None);
        assert!(!projection.0.loading);
        assert!(projection.0.query.is_empty());
        assert!(projection.0.entries.is_empty());
    }

    #[test]
    fn attachment_projection_deduplicates_requests_and_hydrates_every_surface() {
        let image = ChatAttachment {
            path: "/tmp/image.png".into(),
            name: "image.png".into(),
            mime_type: "image/png".into(),
            size: 4,
            preview_data_url: String::new(),
            media_url: String::new(),
        };
        let mut projection = ChatAttachmentProjection::default();
        assert!(
            attachments::ChatAttachmentProjectionMut(&mut projection).merge_selected(
                &ChatAttachments {
                    attachments: vec![image.clone(), image.clone()],
                }
            )
        );
        let mut transcript = ChatTranscriptState {
            items: vec![ChatItem::User {
                event_id: String::new(),
                text: "inspect".into(),
                context: None,
                attachments: vec![image.clone()],
                created_at_ms: 0,
            }],
            ..Default::default()
        };
        let mut snapshot = ChatSnapshot {
            queued: vec![vmux_session::event::QueuedPromptSnapshot {
                id: 1,
                text: String::new(),
                attachments: vec![image.clone()],
            }],
            ..Default::default()
        };

        let paths = hydration::ChatAttachmentProjectionOps(&projection)
            .hydration_paths(&transcript, &snapshot);
        assert_eq!(paths, ["/tmp/image.png"]);
        assert_eq!(
            attachments::ChatAttachmentProjectionMut(&mut projection)
                .start_hydration(&paths)
                .len(),
            1
        );
        assert!(
            attachments::ChatAttachmentProjectionMut(&mut projection)
                .start_hydration(&["/tmp/image.png".into()])
                .is_empty()
        );

        let preview = ChatAttachment {
            preview_data_url: "data:image/png;base64,cG5n".into(),
            ..image
        };
        assert!(
            attachments::ChatAttachmentProjectionMut(&mut projection)
                .finish_hydration(&paths, std::slice::from_ref(&preview))
        );
        assert!(
            hydration::ChatAttachmentProjectionOps(&projection).hydrate_transcript(&mut transcript)
        );
        assert!(
            hydration::ChatAttachmentProjectionOps(&projection).hydrate_snapshot(&mut snapshot)
        );
        assert_eq!(
            projection.selected[0].preview_data_url,
            preview.preview_data_url
        );
        let ChatItem::User { attachments, .. } = &transcript.items[0] else {
            panic!("expected user item");
        };
        assert_eq!(attachments[0].preview_data_url, preview.preview_data_url);
        assert_eq!(
            snapshot.queued[0].attachments[0].preview_data_url,
            preview.preview_data_url
        );
        assert!(
            hydration::ChatAttachmentProjectionOps(&projection)
                .hydration_paths(&transcript, &snapshot)
                .is_empty()
        );
    }

    #[test]
    fn attachment_projection_removes_selected_paths() {
        let mut projection = ChatAttachmentProjection::default();
        attachments::ChatAttachmentProjectionMut(&mut projection).merge_selected(
            &ChatAttachments {
                attachments: vec![ChatAttachment {
                    path: "/tmp/image.png".into(),
                    ..Default::default()
                }],
            },
        );

        assert!(
            attachments::ChatAttachmentProjectionMut(&mut projection)
                .remove_selected("/tmp/image.png")
        );
        assert!(projection.selected.is_empty());
        assert!(
            !attachments::ChatAttachmentProjectionMut(&mut projection)
                .remove_selected("/tmp/image.png")
        );
    }

    #[test]
    fn media_query_paths_decode_percent_escapes() {
        let root = std::env::temp_dir().join(format!(
            "vmux-composer-percent-query-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(root.join("Pictures")).unwrap();
        std::fs::write(root.join("Pictures/My Image%.png"), "png").unwrap();

        let matched =
            ComposerFileQuery::new(root.clone(), "Pictures/My%20Image%25.png".to_string())
                .search(1);
        assert_eq!(matched.entries.len(), 1);
        assert_eq!(matched.entries[0].name, "My Image%.png");
        assert_eq!(matched.entries[0].parent, "Pictures");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn media_thumbnail_is_small_png_data_url() {
        let path =
            std::env::temp_dir().join(format!("vmux-media-thumbnail-{}.png", uuid::Uuid::new_v4()));
        let image = image::RgbaImage::from_pixel(2048, 1024, image::Rgba([20, 40, 60, 255]));
        image.save(&path).unwrap();
        let source_size = std::fs::metadata(&path).unwrap().len();

        let data_url = AttachmentMedia(&path).thumbnail_data_url(source_size);

        std::fs::remove_file(path).unwrap();
        let encoded = data_url.strip_prefix("data:image/png;base64,").unwrap();
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .unwrap();
        let thumbnail = image::load_from_memory(&bytes).unwrap();
        assert_eq!(
            thumbnail.width().max(thumbnail.height()),
            ChatAttachmentTask::THUMBNAIL_MAX_EDGE,
            "a preview is bounded by the edge the composer and the transcript draw it at"
        );
    }

    #[test]
    fn clipboard_tiff_is_converted_to_png() {
        let image = image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            4,
            3,
            image::Rgba([20, 40, 60, 255]),
        ));
        let mut tiff = std::io::Cursor::new(Vec::new());
        image.write_to(&mut tiff, image::ImageFormat::Tiff).unwrap();

        let png = MediaFsIo::tiff_to_png(&tiff.into_inner()).unwrap();
        let decoded = image::load_from_memory_with_format(&png, image::ImageFormat::Png).unwrap();

        assert_eq!((decoded.width(), decoded.height()), (4, 3));
    }
}
