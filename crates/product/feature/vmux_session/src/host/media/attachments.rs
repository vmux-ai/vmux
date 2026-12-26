use std::collections::HashMap;
use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_api::command_bar::{
    CommandBarUiState, CommandPaletteRemoveAttachmentRequest, PromptRequest,
};
use vmux_api::prompt_media::{PromptComposerAttachment, PromptMediaOption};
use vmux_job::{BlockingTaskFailed, JobSet};
use vmux_ui::file_icon::FilePath;

use super::super::prompt::ChatPromptFocusRevision;
use super::super::session::{
    ChatAttachmentProjection, ChatMediaProjection, ChatSnapshotProjection,
    ChatTranscriptProjection, SessionView,
};
use super::hydration::{
    AttachmentHydrator, AttachmentTasks, ChatAttachmentDelivery, ChatAttachmentJobsPlugin,
    ChatAttachmentOutcome, ChatAttachmentTask,
};
use super::video::{Source as VideoSource, VideoServer};
use crate as vmux_session;
use crate::event::{
    ChatAttachPaths, ChatAttachment, ChatAttachments, ChatComposerMedia, ChatPromptFocusEffect,
    ChatRemoveAttachment,
};

pub(super) struct AttachmentsPlugin;

impl Plugin for AttachmentsPlugin {
    fn build(&self, app: &mut App) {
        app.register_required_components::<SessionView, ChatAttachmentProjection>()
            .add_plugins((
                vmux_ecs::TokioRuntimePlugin::default(),
                ChatAttachmentJobsPlugin,
            ))
            .init_resource::<VideoServer>()
            .add_observer(attach_paths)
            .add_observer(remove)
            .add_observer(remove_command_bar_video)
            .add_observer(clear_command_bar_videos)
            .add_observer(clear_command_bar_videos_on_dismiss)
            .add_observer(hydrate)
            .add_observer(apply_selected)
            .add_observer(apply_hydrated)
            .add_systems(Update, drain.in_set(JobSet::Apply))
            .add_systems(PostUpdate, project);
    }
}

#[derive(Event)]
pub struct ChatAttachmentHydrationRequest {
    pub webview: Entity,
    pub paths: Vec<String>,
}

#[derive(Component, Default, PartialEq, Eq)]
struct ChatComposerMediaProjection(ChatComposerMedia);

#[derive(Component, Default)]
struct CommandBarVideos(HashMap<String, VideoSource>);

#[derive(SystemParam)]
struct NonSessionAttachmentDelivery<'w, 's> {
    tasks: AttachmentTasks<'w, 's>,
    videos: Query<'w, 's, &'static mut CommandBarVideos, Without<SessionView>>,
}

impl NonSessionAttachmentDelivery<'_, '_> {
    fn deliver(
        &mut self,
        webview: Entity,
        delivery: ChatAttachmentDelivery,
        attachments: Vec<ChatAttachment>,
        videos: HashMap<String, VideoSource>,
        inserted_videos: &mut HashMap<Entity, HashMap<String, VideoSource>>,
    ) {
        if !videos.is_empty() {
            if let Ok(mut retained) = self.videos.get_mut(webview) {
                retained.0.extend(videos);
            } else {
                inserted_videos.entry(webview).or_default().extend(videos);
            }
        }
        let response = ChatAttachments {
            attachments: attachments.clone(),
        };
        self.tasks
            .commands
            .trigger(vmux_ecs::UiStateWrite::<CommandBarUiState>::from_event(
                webview, &response,
            ));
        if matches!(delivery, ChatAttachmentDelivery::Selected) {
            let paths = attachments
                .iter()
                .filter(|attachment| {
                    attachment.mime_type.starts_with("image/")
                        || attachment.mime_type.starts_with("video/")
                })
                .map(|attachment| PathBuf::from(&attachment.path))
                .collect();
            self.tasks
                .spawn(webview, ChatAttachmentDelivery::Hydrated, paths);
        }
    }
}

#[derive(EntityEvent)]
pub(super) struct ApplySelectedAttachments {
    #[event_target]
    pub(super) webview: Entity,
    pub(super) attachments: Vec<ChatAttachment>,
    pub(super) videos: HashMap<String, VideoSource>,
}

#[derive(EntityEvent)]
pub(super) struct ApplyHydratedAttachments {
    #[event_target]
    pub(super) webview: Entity,
    pub(super) paths: Vec<String>,
    pub(super) attachments: Vec<ChatAttachment>,
    pub(super) videos: HashMap<String, VideoSource>,
}

fn attach_paths(trigger: On<vmux_ecs::UiEvent<ChatAttachPaths>>, mut tasks: AttachmentTasks) {
    let paths = trigger
        .event()
        .payload
        .paths
        .iter()
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .collect();
    tasks.selected(trigger.event().page, paths);
}

fn hydrate(
    trigger: On<ChatAttachmentHydrationRequest>,
    mut projections: Query<&mut ChatAttachmentProjection, With<SessionView>>,
    mut tasks: AttachmentTasks,
) {
    let request = trigger.event();
    let Ok(mut projection) = projections.get_mut(request.webview) else {
        return;
    };
    let mut paths = Vec::new();
    for path in &request.paths {
        if path.is_empty()
            || projection.resolved.contains(path)
            || !projection.pending.insert(path.clone())
        {
            continue;
        }
        paths.push(PathBuf::from(path));
    }
    tasks.spawn(request.webview, ChatAttachmentDelivery::Hydrated, paths);
}

fn remove(
    trigger: On<vmux_ecs::UiEvent<ChatRemoveAttachment>>,
    mut projections: Query<
        (&mut ChatAttachmentProjection, &mut ChatPromptFocusRevision),
        With<SessionView>,
    >,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    let Ok((mut projection, mut focus)) = projections.get_mut(webview) else {
        return;
    };
    let previous = projection.selected.len();
    projection
        .selected
        .retain(|attachment| attachment.path != trigger.event().payload.path);
    if projection.selected.len() == previous {
        return;
    }
    focus.0 = focus.0.wrapping_add(1).max(1);
    commands.trigger(
        vmux_ecs::UiStateWrite::<vmux_session::state::ChatUiState>::from_event(
            webview,
            &ChatAttachments {
                attachments: projection.selected.clone(),
            },
        ),
    );
    commands.trigger(
        vmux_ecs::UiStateWrite::<vmux_session::state::ChatUiState>::from_event(
            webview,
            &ChatPromptFocusEffect { revision: focus.0 },
        ),
    );
}

fn remove_command_bar_video(
    trigger: On<vmux_ecs::UiEvent<CommandPaletteRemoveAttachmentRequest>>,
    mut videos: Query<&mut CommandBarVideos>,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    let Ok(mut retained) = videos.get_mut(webview) else {
        return;
    };
    retained.0.remove(&trigger.event().payload.path);
    if retained.0.is_empty() {
        commands.entity(webview).remove::<CommandBarVideos>();
    }
}

fn clear_command_bar_videos(
    trigger: On<vmux_ecs::UiEvent<PromptRequest>>,
    videos: Query<(), With<CommandBarVideos>>,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    if videos.contains(webview) {
        commands.entity(webview).remove::<CommandBarVideos>();
    }
}

fn clear_command_bar_videos_on_dismiss(
    trigger: On<vmux_feature::command::CommandBarDismiss>,
    videos: Query<(), With<CommandBarVideos>>,
    mut commands: Commands,
) {
    let webview = trigger.event_target();
    if videos.contains(webview) {
        commands.entity(webview).remove::<CommandBarVideos>();
    }
}

fn apply_selected(
    mut trigger: On<ApplySelectedAttachments>,
    mut projections: Query<
        (
            &mut ChatAttachmentProjection,
            &mut ChatPromptFocusRevision,
            &ChatTranscriptProjection,
            &ChatSnapshotProjection,
        ),
        With<SessionView>,
    >,
    mut commands: Commands,
) {
    let webview = trigger.event_target();
    let Ok((mut projection, mut focus, transcript, snapshot)) = projections.get_mut(webview) else {
        return;
    };
    let videos = std::mem::take(&mut trigger.event_mut().videos);
    let attachments = std::mem::take(&mut trigger.event_mut().attachments);
    projection.videos.extend(videos);
    let incoming = ChatAttachments { attachments };
    for attachment in &incoming.attachments {
        if attachment.preview_data_url.is_empty() {
            continue;
        }
        projection.resolved.insert(attachment.path.clone());
        projection
            .previews
            .insert(attachment.path.clone(), attachment.clone());
    }
    let mut changed = incoming.merge_into(&mut projection.selected);
    let projection_ref = &mut *projection;
    for attachment in &mut projection_ref.selected {
        let Some(preview) = projection_ref.previews.get(&attachment.path) else {
            continue;
        };
        if attachment.preview_data_url.is_empty() && !preview.preview_data_url.is_empty() {
            attachment
                .preview_data_url
                .clone_from(&preview.preview_data_url);
            changed = true;
        }
        if attachment.media_url.is_empty() && !preview.media_url.is_empty() {
            attachment.media_url.clone_from(&preview.media_url);
            changed = true;
        }
    }
    if changed {
        focus.0 = focus.0.wrapping_add(1).max(1);
        commands.trigger(
            vmux_ecs::UiStateWrite::<vmux_session::state::ChatUiState>::from_event(
                webview,
                &ChatAttachments {
                    attachments: projection.selected.clone(),
                },
            ),
        );
        commands.trigger(
            vmux_ecs::UiStateWrite::<vmux_session::state::ChatUiState>::from_event(
                webview,
                &ChatPromptFocusEffect { revision: focus.0 },
            ),
        );
    }
    let paths = AttachmentHydrator::hydration_paths(&projection, &transcript.state, &snapshot.0);
    if !paths.is_empty() {
        commands.trigger(ChatAttachmentHydrationRequest { webview, paths });
    }
}

fn apply_hydrated(
    mut trigger: On<ApplyHydratedAttachments>,
    mut projections: Query<
        (
            &mut ChatAttachmentProjection,
            &mut ChatTranscriptProjection,
            &mut ChatSnapshotProjection,
        ),
        With<SessionView>,
    >,
    mut commands: Commands,
) {
    let webview = trigger.event_target();
    let Ok((mut projection, mut transcript, mut snapshot)) = projections.get_mut(webview) else {
        return;
    };
    let videos = std::mem::take(&mut trigger.event_mut().videos);
    let requested = std::mem::take(&mut trigger.event_mut().paths);
    let attachments = std::mem::take(&mut trigger.event_mut().attachments);
    projection.videos.extend(videos);
    for path in &requested {
        projection.pending.remove(path);
        projection.resolved.insert(path.clone());
    }
    for attachment in &attachments {
        projection
            .previews
            .insert(attachment.path.clone(), attachment.clone());
    }
    let mut selected_changed = false;
    let projection_ref = &mut *projection;
    for attachment in &mut projection_ref.selected {
        let Some(preview) = projection_ref.previews.get(&attachment.path) else {
            continue;
        };
        if attachment.preview_data_url.is_empty() && !preview.preview_data_url.is_empty() {
            attachment
                .preview_data_url
                .clone_from(&preview.preview_data_url);
            selected_changed = true;
        }
        if attachment.media_url.is_empty() && !preview.media_url.is_empty() {
            attachment.media_url.clone_from(&preview.media_url);
            selected_changed = true;
        }
    }
    let transcript_changed =
        AttachmentHydrator::hydrate_transcript(&projection, &mut transcript.state);
    let snapshot_changed = AttachmentHydrator::hydrate_snapshot(&projection, &mut snapshot.0);
    if selected_changed {
        commands.trigger(
            vmux_ecs::UiStateWrite::<vmux_session::state::ChatUiState>::from_event(
                webview,
                &ChatAttachments {
                    attachments: projection.selected.clone(),
                },
            ),
        );
    }
    if transcript_changed {
        commands.trigger(
            vmux_ecs::UiStateWrite::<vmux_session::state::ChatUiState>::from_event(
                webview,
                &transcript.state,
            ),
        );
    }
    if snapshot_changed {
        commands.trigger(
            vmux_ecs::UiStateWrite::<vmux_session::state::ChatUiState>::from_event(
                webview,
                &snapshot.0,
            ),
        );
    }
    let paths = AttachmentHydrator::hydration_paths(&projection, &transcript.state, &snapshot.0);
    if !paths.is_empty() {
        commands.trigger(ChatAttachmentHydrationRequest { webview, paths });
    }
}

fn drain(
    mut tasks: Query<
        (
            Entity,
            &mut ChatAttachmentTask,
            Option<&mut ChatAttachmentOutcome>,
            Option<&BlockingTaskFailed<ChatAttachmentOutcome>>,
        ),
        Or<(
            With<ChatAttachmentOutcome>,
            With<BlockingTaskFailed<ChatAttachmentOutcome>>,
        )>,
    >,
    views: Query<(), With<SessionView>>,
    mut delivery: NonSessionAttachmentDelivery,
) {
    let mut inserted_videos: HashMap<Entity, HashMap<String, VideoSource>> = HashMap::new();
    for (entity, mut pending, outcome, failed) in &mut tasks {
        let result = match (outcome, failed) {
            (Some(mut outcome), _) => std::mem::take(&mut outcome.0),
            (None, Some(_)) => super::hydration::AttachmentResult::default(),
            (None, None) => continue,
        };
        if views.contains(pending.webview) {
            match pending.delivery {
                ChatAttachmentDelivery::Selected => {
                    delivery.tasks.commands.trigger(ApplySelectedAttachments {
                        webview: pending.webview,
                        attachments: result.attachments,
                        videos: result.videos,
                    });
                }
                ChatAttachmentDelivery::Hydrated => {
                    delivery.tasks.commands.trigger(ApplyHydratedAttachments {
                        webview: pending.webview,
                        paths: std::mem::take(&mut pending.paths),
                        attachments: result.attachments,
                        videos: result.videos,
                    });
                }
            }
        } else {
            delivery.deliver(
                pending.webview,
                pending.delivery,
                result.attachments,
                result.videos,
                &mut inserted_videos,
            );
        }
        delivery.tasks.commands.entity(entity).despawn();
    }
    for (webview, videos) in inserted_videos {
        delivery
            .tasks
            .commands
            .entity(webview)
            .try_insert(CommandBarVideos(videos));
    }
}

fn project(
    views: Query<
        (
            Entity,
            &ChatMediaProjection,
            &ChatAttachmentProjection,
            Option<&ChatComposerMediaProjection>,
        ),
        Or<(
            Changed<ChatMediaProjection>,
            Changed<ChatAttachmentProjection>,
        )>,
    >,
    mut commands: Commands,
) {
    for (webview, media, attachments, current) in &views {
        let mut options = Vec::with_capacity(media.0.entries.len());
        for entry in &media.0.entries {
            options.push(PromptMediaOption {
                key: format!("media-{}", entry.path),
                name: entry.name.clone(),
                display_path: entry.display_path(),
                preview_data_url: entry.preview_data_url.clone(),
                label: FilePath(&entry.name).extension_label(),
                is_dir: entry.is_dir,
            });
        }
        let state = ChatAttachments {
            attachments: attachments.selected.clone(),
        };
        let mut rendered = Vec::with_capacity(state.attachments.len());
        for (index, attachment) in state.attachments.iter().enumerate() {
            rendered.push(PromptComposerAttachment {
                key: format!("attachment-{}", attachment.path),
                name: attachment.name.clone(),
                label: FilePath(&attachment.name).extension_label(),
                preview_data_url: attachment.preview_data_url.clone(),
                remove_index: Some(index as u32),
            });
        }
        let projection = ChatComposerMediaProjection(ChatComposerMedia {
            options,
            attachments: rendered,
        });
        if current.is_some_and(|current| current == &projection) {
            continue;
        }
        commands
            .entity(webview)
            .insert(ChatComposerMediaProjection(projection.0.clone()));
        commands.trigger(
            vmux_ecs::UiStateWrite::<vmux_session::state::ChatUiState>::from_event(
                webview,
                &projection.0,
            ),
        );
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpStream;
    use std::time::Duration;

    use vmux_api::UiStatePatch;
    use vmux_api::command_bar::{CommandBarUiStatePatch, OpenId};

    use super::*;

    #[derive(Resource, Default)]
    struct RecordedCommandBarAttachments(Vec<ChatAttachments>);

    fn capture_command_bar(
        trigger: On<vmux_ecs::UiStateWrite<CommandBarUiState>>,
        mut recorded: ResMut<RecordedCommandBarAttachments>,
    ) {
        if let Some(attachments) =
            <CommandBarUiStatePatch as UiStatePatch<ChatAttachments>>::payload(
                &trigger.event().update,
            )
        {
            recorded.0.push(attachments.clone());
        }
    }

    struct VideoProbe(url::Url);

    impl VideoProbe {
        fn get(&self) -> String {
            let port = self.0.port().unwrap();
            let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            stream
                .set_write_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            write!(
                stream,
                "GET {} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n",
                self.0.path()
            )
            .unwrap();
            let mut response = String::new();
            stream.read_to_string(&mut response).unwrap();
            response
        }
    }

    #[test]
    fn command_bar_video_attachment_remains_fetchable_after_drain() {
        let directory = vmux_test::TestTempDir::new("vmux-session-attach").unwrap();
        let path = directory.path().join("clip.mp4");
        std::fs::write(&path, b"0123456789").unwrap();
        let path_str = path.to_string_lossy().into_owned();

        let mut app = App::new();
        app.add_plugins((
            (
                bevy_app::TaskPoolPlugin::default(),
                bevy_time::TimePlugin,
                vmux_ecs::time::TimePlugin,
                vmux_ecs::OperationPlugin,
                vmux_job::JobsPlugin,
            ),
            AttachmentsPlugin,
        ))
        .init_resource::<RecordedCommandBarAttachments>()
        .add_observer(capture_command_bar);
        let webview = app.world_mut().spawn_empty().id();
        app.update();

        app.world_mut().trigger(vmux_ecs::UiEvent {
            page: webview,
            payload: ChatAttachPaths {
                paths: vec![path_str.clone()],
            },
        });

        let mut media_url = String::new();
        for _ in 0..200 {
            app.update();
            if let Some(url) = app
                .world()
                .resource::<RecordedCommandBarAttachments>()
                .0
                .iter()
                .flat_map(|batch| batch.attachments.iter())
                .find(|attachment| !attachment.media_url.is_empty())
                .map(|attachment| attachment.media_url.clone())
            {
                media_url = url;
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!media_url.is_empty());

        let probe = VideoProbe(url::Url::parse(&media_url).unwrap());
        let response = probe.get();
        assert!(response.starts_with("HTTP/1.1 200 OK"));
        assert!(response.ends_with("\r\n\r\n0123456789"));

        app.world_mut().trigger(vmux_ecs::UiEvent {
            page: webview,
            payload: CommandPaletteRemoveAttachmentRequest {
                open_id: OpenId::default(),
                path: path_str,
            },
        });
        app.world_mut().flush();
        assert!(probe.get().starts_with("HTTP/1.1 404"));
    }
}
