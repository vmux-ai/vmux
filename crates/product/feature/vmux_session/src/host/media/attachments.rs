use std::collections::HashMap;
use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_api::command_bar::{
    CommandBarUiState, CommandPaletteRemoveAttachmentRequest, PromptRequest,
};
use vmux_api::prompt_media::{PromptComposerAttachment, PromptMediaOption};
use vmux_ui::file_icon::FilePath;

use super::super::prompt::ChatPromptFocusRevision;
use super::super::session::{
    ChatAttachmentProjection, ChatMediaProjection, ChatSnapshotProjection,
    ChatTranscriptProjection, SessionView,
};
use super::hydration::{AttachmentTasks, ChatAttachmentDelivery, ChatAttachmentTask};
use crate as vmux_session;
use crate::event::{
    ChatAttachPaths, ChatAttachment, ChatAttachments, ChatComposerMedia, ChatRemoveAttachment,
};

pub(super) struct AttachmentsPlugin;

impl Plugin for AttachmentsPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(attach_paths)
            .add_observer(remove)
            .add_observer(remove_command_bar_video)
            .add_observer(clear_command_bar_videos)
            .add_observer(clear_command_bar_videos_on_dismiss)
            .add_observer(hydrate)
            .add_systems(Update, drain)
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
struct CommandBarVideos(HashMap<String, crate::driver::video::Source>);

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
        videos: HashMap<String, crate::driver::video::Source>,
        inserted_videos: &mut HashMap<Entity, HashMap<String, crate::driver::video::Source>>,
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

pub struct ChatAttachmentProjectionMut<'a>(pub &'a mut ChatAttachmentProjection);

impl ChatAttachmentProjectionMut<'_> {
    pub(super) fn merge_selected(&mut self, incoming: &ChatAttachments) -> bool {
        for attachment in &incoming.attachments {
            if attachment.preview_data_url.is_empty() {
                continue;
            }
            self.0.resolved.insert(attachment.path.clone());
            self.0
                .previews
                .insert(attachment.path.clone(), attachment.clone());
        }
        let merged = incoming.merge_into(&mut self.0.selected);
        self.hydrate_selected() || merged
    }

    pub(super) fn remove_selected(&mut self, path: &str) -> bool {
        let previous = self.0.selected.len();
        self.0.selected.retain(|attachment| attachment.path != path);
        self.0.selected.len() != previous
    }

    pub fn clear_selected(&mut self) -> bool {
        if self.0.selected.is_empty() {
            return false;
        }
        self.0.selected.clear();
        true
    }

    pub fn state(&self) -> ChatAttachments {
        ChatAttachments {
            attachments: self.0.selected.clone(),
        }
    }

    pub(super) fn start_hydration(&mut self, paths: &[String]) -> Vec<PathBuf> {
        let mut started = Vec::new();
        for path in paths {
            if path.is_empty()
                || self.0.resolved.contains(path)
                || !self.0.pending.insert(path.clone())
            {
                continue;
            }
            started.push(PathBuf::from(path));
        }
        started
    }

    pub(super) fn finish_hydration(
        &mut self,
        requested: &[String],
        attachments: &[ChatAttachment],
    ) -> bool {
        for path in requested {
            self.0.pending.remove(path);
            self.0.resolved.insert(path.clone());
        }
        for attachment in attachments {
            self.0
                .previews
                .insert(attachment.path.clone(), attachment.clone());
        }
        self.hydrate_selected()
    }

    fn hydrate_selected(&mut self) -> bool {
        let previews = &self.0.previews;
        let mut changed = false;
        for attachment in &mut self.0.selected {
            let Some(preview) = previews.get(&attachment.path) else {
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
        changed
    }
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
    let paths = ChatAttachmentProjectionMut(&mut projection).start_hydration(&request.paths);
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
    if !ChatAttachmentProjectionMut(&mut projection).remove_selected(&trigger.event().payload.path)
    {
        return;
    }
    commands.trigger(
        vmux_ecs::UiStateWrite::<vmux_session::state::ChatUiState>::from_event(
            webview,
            &ChatAttachmentProjectionMut(&mut projection).state(),
        ),
    );
    commands.trigger(
        vmux_ecs::UiStateWrite::<vmux_session::state::ChatUiState>::from_event(
            webview,
            &super::super::prompt::ChatPromptFocusRevisionMut(&mut focus).next(),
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
    trigger: On<vmux_command::CommandBarDismiss>,
    videos: Query<(), With<CommandBarVideos>>,
    mut commands: Commands,
) {
    let webview = trigger.event_target();
    if videos.contains(webview) {
        commands.entity(webview).remove::<CommandBarVideos>();
    }
}

fn drain(
    mut tasks: Query<(Entity, &mut ChatAttachmentTask)>,
    mut projections: Query<
        (
            &mut ChatAttachmentProjection,
            &mut ChatPromptFocusRevision,
            &mut ChatTranscriptProjection,
            &mut ChatSnapshotProjection,
        ),
        With<SessionView>,
    >,
    mut delivery: NonSessionAttachmentDelivery,
    wake: Option<Res<vmux_ecs::JobWake>>,
) {
    let mut inserted_videos: HashMap<Entity, HashMap<String, crate::driver::video::Source>> =
        HashMap::new();
    for (entity, mut pending) in &mut tasks {
        let Some(result) = vmux_ecs::TaskPoll(wake.as_deref()).poll(&mut pending.task) else {
            continue;
        };
        let attachments = result.attachments;
        if let Ok((mut projection, mut focus, mut transcript, mut snapshot)) =
            projections.get_mut(pending.webview)
        {
            projection.videos.extend(result.videos);
            match pending.delivery {
                ChatAttachmentDelivery::Selected => {
                    let incoming = ChatAttachments { attachments };
                    if ChatAttachmentProjectionMut(&mut projection).merge_selected(&incoming) {
                        delivery.tasks.commands.trigger(vmux_ecs::UiStateWrite::<
                            vmux_session::state::ChatUiState,
                        >::from_event(
                            pending.webview,
                            &ChatAttachmentProjectionMut(&mut projection).state(),
                        ));
                        delivery.tasks.commands.trigger(vmux_ecs::UiStateWrite::<
                            vmux_session::state::ChatUiState,
                        >::from_event(
                            pending.webview,
                            &super::super::prompt::ChatPromptFocusRevisionMut(&mut focus).next(),
                        ));
                    }
                }
                ChatAttachmentDelivery::Hydrated => {
                    let selected_changed = ChatAttachmentProjectionMut(&mut projection)
                        .finish_hydration(&pending.paths, &attachments);
                    let transcript_changed =
                        super::hydration::ChatAttachmentProjectionOps(&projection)
                            .hydrate_transcript(&mut transcript.state);
                    let snapshot_changed =
                        super::hydration::ChatAttachmentProjectionOps(&projection)
                            .hydrate_snapshot(&mut snapshot.0);
                    if selected_changed {
                        delivery.tasks.commands.trigger(vmux_ecs::UiStateWrite::<
                            vmux_session::state::ChatUiState,
                        >::from_event(
                            pending.webview,
                            &ChatAttachmentProjectionMut(&mut projection).state(),
                        ));
                    }
                    if transcript_changed {
                        delivery.tasks.commands.trigger(vmux_ecs::UiStateWrite::<
                            vmux_session::state::ChatUiState,
                        >::from_event(
                            pending.webview, &transcript.state
                        ));
                    }
                    if snapshot_changed {
                        delivery.tasks.commands.trigger(vmux_ecs::UiStateWrite::<
                            vmux_session::state::ChatUiState,
                        >::from_event(
                            pending.webview, &snapshot.0
                        ));
                    }
                }
            }
            let paths = super::hydration::ChatAttachmentProjectionOps(&projection)
                .hydration_paths(&transcript.state, &snapshot.0);
            if !paths.is_empty() {
                delivery
                    .tasks
                    .commands
                    .trigger(ChatAttachmentHydrationRequest {
                        webview: pending.webview,
                        paths,
                    });
            }
        } else {
            delivery.deliver(
                pending.webview,
                pending.delivery,
                attachments,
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

type ChangedMediaViews<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ChatMediaProjection,
        &'static ChatAttachmentProjection,
        Option<&'static ChatComposerMediaProjection>,
    ),
    Or<(
        Changed<ChatMediaProjection>,
        Changed<ChatAttachmentProjection>,
    )>,
>;

fn project(views: ChangedMediaViews, mut commands: Commands) {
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
                vmux_ecs::UiStateWriteOps(trigger.event()).update(),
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
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("clip.mp4");
        std::fs::write(&path, b"0123456789").unwrap();
        let path_str = path.to_string_lossy().into_owned();

        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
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
