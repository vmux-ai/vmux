use std::path::PathBuf;

use bevy::prelude::*;
use bevy::tasks::futures_lite::future;
use bevy_cef::prelude::UiInput;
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

impl ChatAttachmentProjection {
    pub(super) fn merge_selected(&mut self, incoming: &ChatAttachments) -> bool {
        for attachment in &incoming.attachments {
            if attachment.preview_data_url.is_empty() {
                continue;
            }
            self.resolved.insert(attachment.path.clone());
            self.previews
                .insert(attachment.path.clone(), attachment.clone());
        }
        let merged = incoming.merge_into(&mut self.selected);
        self.hydrate_selected() || merged
    }

    pub(super) fn remove_selected(&mut self, path: &str) -> bool {
        let previous = self.selected.len();
        self.selected.retain(|attachment| attachment.path != path);
        self.selected.len() != previous
    }

    pub fn clear_selected(&mut self) -> bool {
        if self.selected.is_empty() {
            return false;
        }
        self.selected.clear();
        true
    }

    pub fn state(&self) -> ChatAttachments {
        ChatAttachments {
            attachments: self.selected.clone(),
        }
    }

    pub(super) fn start_hydration(&mut self, paths: &[String]) -> Vec<PathBuf> {
        let mut started = Vec::new();
        for path in paths {
            if path.is_empty() || self.resolved.contains(path) || !self.pending.insert(path.clone())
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
            self.pending.remove(path);
            self.resolved.insert(path.clone());
        }
        for attachment in attachments {
            self.previews
                .insert(attachment.path.clone(), attachment.clone());
        }
        self.hydrate_selected()
    }

    fn hydrate_selected(&mut self) -> bool {
        let previews = &self.previews;
        let mut changed = false;
        for attachment in &mut self.selected {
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

fn attach_paths(trigger: On<UiInput<ChatAttachPaths>>, mut tasks: AttachmentTasks) {
    let paths = trigger
        .event()
        .payload
        .paths
        .iter()
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .collect();
    tasks.selected(trigger.event().webview, paths);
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
    let paths = projection.start_hydration(&request.paths);
    tasks.spawn(request.webview, ChatAttachmentDelivery::Hydrated, paths);
}

fn remove(
    trigger: On<UiInput<ChatRemoveAttachment>>,
    mut projections: Query<
        (&mut ChatAttachmentProjection, &mut ChatPromptFocusRevision),
        With<SessionView>,
    >,
    mut commands: Commands,
) {
    let webview = trigger.event().webview;
    let Ok((mut projection, mut focus)) = projections.get_mut(webview) else {
        return;
    };
    if !projection.remove_selected(&trigger.event().payload.path) {
        return;
    }
    commands.trigger(
        vmux_ecs::UiStateWrite::<vmux_session::state::ChatUiState>::from_event(
            webview,
            &projection.state(),
        ),
    );
    commands.trigger(
        vmux_ecs::UiStateWrite::<vmux_session::state::ChatUiState>::from_event(
            webview,
            &focus.next(),
        ),
    );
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
    mut attachment_tasks: AttachmentTasks,
) {
    for (entity, mut pending) in &mut tasks {
        let Some(result) = future::block_on(future::poll_once(&mut pending.task)) else {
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
                    if projection.merge_selected(&incoming) {
                        attachment_tasks.commands.trigger(vmux_ecs::UiStateWrite::<
                            vmux_session::state::ChatUiState,
                        >::from_event(
                            pending.webview, &projection.state()
                        ));
                        attachment_tasks.commands.trigger(vmux_ecs::UiStateWrite::<
                            vmux_session::state::ChatUiState,
                        >::from_event(
                            pending.webview, &focus.next()
                        ));
                    }
                }
                ChatAttachmentDelivery::Hydrated => {
                    let selected_changed =
                        projection.finish_hydration(&pending.paths, &attachments);
                    let transcript_changed = projection.hydrate_transcript(&mut transcript.state);
                    let snapshot_changed = projection.hydrate_snapshot(&mut snapshot.0);
                    if selected_changed {
                        attachment_tasks.commands.trigger(vmux_ecs::UiStateWrite::<
                            vmux_session::state::ChatUiState,
                        >::from_event(
                            pending.webview, &projection.state()
                        ));
                    }
                    if transcript_changed {
                        attachment_tasks.commands.trigger(vmux_ecs::UiStateWrite::<
                            vmux_session::state::ChatUiState,
                        >::from_event(
                            pending.webview, &transcript.state
                        ));
                    }
                    if snapshot_changed {
                        attachment_tasks.commands.trigger(vmux_ecs::UiStateWrite::<
                            vmux_session::state::ChatUiState,
                        >::from_event(
                            pending.webview, &snapshot.0
                        ));
                    }
                }
            }
            let paths = projection.hydration_paths(&transcript.state, &snapshot.0);
            if !paths.is_empty() {
                attachment_tasks
                    .commands
                    .trigger(ChatAttachmentHydrationRequest {
                        webview: pending.webview,
                        paths,
                    });
            }
        } else {
            let response = ChatAttachments {
                attachments: attachments.clone(),
            };
            attachment_tasks.commands.trigger(vmux_ecs::UiStateWrite::<
                vmux_api::command_bar::CommandBarUiState,
            >::from_event(pending.webview, &response));
            if matches!(pending.delivery, ChatAttachmentDelivery::Selected) {
                let paths = attachments
                    .iter()
                    .filter(|attachment| {
                        attachment.mime_type.starts_with("image/")
                            || attachment.mime_type.starts_with("video/")
                    })
                    .map(|attachment| PathBuf::from(&attachment.path))
                    .collect();
                attachment_tasks.spawn(pending.webview, ChatAttachmentDelivery::Hydrated, paths);
            }
        }
        attachment_tasks.commands.entity(entity).despawn();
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
        let state = attachments.state();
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
