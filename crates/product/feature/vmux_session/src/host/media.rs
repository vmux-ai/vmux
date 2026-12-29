use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{Cwd, OperationBundle, OperationState, OperationTarget};
use vmux_job::{BlockingTaskFailed, JobSet};
use vmux_window::dialog::{FilePickOutcome, FilePickSpec, NativeDialogPlugin, NativeDialogSet};

pub use attachments::AttachmentHydrationRequest;
use attachments::AttachmentsPlugin;
pub(crate) use hydration::AttachmentMedia;
use hydration::{ChatAttachmentDelivery, SpawnAttachmentTask};
#[cfg(test)]
use jobs::ClipboardTiff;
use jobs::{
    ChatMediaListOutcome, ChatMediaPreviewOutcome, ClipboardImageOutcome, MediaJobsPlugin,
    PendingChatMediaList, PendingChatMediaPreview, PendingClipboardImage, PendingComposerFileQuery,
};
#[cfg(test)]
use search::ComposerFileQuery;

#[cfg(test)]
use super::session::ChatAttachmentProjection;
use super::session::{ChatMediaProjection, SessionView, SessionViews};
use crate as vmux_session;
use crate::event::{
    ChatAttachPaths, ChatMediaListRequest, ChatMediaQueryRequest, ChatPasteMedia, ChatPickFiles,
    ChatRemoveAttachment,
};
#[cfg(test)]
use crate::event::{ChatAttachment, ChatItem, ChatMediaEntries, ChatMediaEntry};

pub(crate) mod attachments;
pub(crate) mod hydration;
mod jobs;
pub(crate) mod search;
pub(crate) mod video;

pub struct ChatMediaPlugin;

impl Plugin for ChatMediaPlugin {
    fn build(&self, app: &mut App) {
        app.register_required_components::<SessionView, ChatMediaProjection>()
            .add_plugins((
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
                MediaJobsPlugin,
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
                    (drain_list_tasks, drain_preview_tasks, drain_clipboard_tasks)
                        .in_set(JobSet::Apply),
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
}

#[derive(Component)]
struct ChatMediaPreviewTask {
    webview: Entity,
}

#[derive(Component)]
struct ClipboardImageTask {
    webview: Entity,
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

fn list_request(
    trigger: On<vmux_ecs::UiEvent<ChatMediaListRequest>>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    let request = trigger.event().payload.clone();
    commands.spawn((
        OperationBundle::named("session.media_list"),
        ChatMediaListTask {
            webview: trigger.event().page,
        },
        PendingChatMediaList {
            request_id: request.request_id,
            query: request.query,
        },
    ));
    if let Some(wake) = &wake {
        wake.0.wake_by_ref();
    }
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
    projection.0.request_id = projection.0.request_id.wrapping_add(1).max(1);
    let request = match query {
        Some(query) => {
            projection.0.query.clone_from(&query);
            projection.0.loading = projection.0.entries.is_empty();
            Some((projection.0.request_id, query))
        }
        None => {
            projection.0.query.clear();
            projection.0.entries.clear();
            projection.0.loading = false;
            None
        }
    };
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
    commands.spawn((
        OperationBundle::named("session.composer_file_query"),
        ChatMediaListTask { webview },
        PendingComposerFileQuery {
            request_id,
            root,
            query,
        },
    ));
    if let Some(wake) = &wake {
        wake.0.wake_by_ref();
    }
}

fn pick_files(trigger: On<vmux_ecs::UiEvent<ChatPickFiles>>, mut commands: Commands) {
    let webview = trigger.event().page;
    let mut request = FilePickSpec::default().multiple(true);
    if let Some(home) = vmux_path::UserHome::current() {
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
    picks: Populated<(
        Entity,
        &PendingFilePick,
        Option<&FilePickOutcome>,
        &OperationState,
    )>,
    mut commands: Commands,
) {
    for (entity, pick, result, state) in &picks {
        if let Some(result) = result {
            if !result.0.is_empty() {
                commands.trigger(SpawnAttachmentTask {
                    webview: pick.webview,
                    delivery: ChatAttachmentDelivery::Selected,
                    paths: result.0.clone(),
                });
            }
            commands.entity(entity).despawn();
            continue;
        }
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).despawn();
        }
    }
}

fn paste(
    trigger: On<vmux_ecs::UiEvent<ChatPasteMedia>>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    commands.spawn((
        OperationBundle::named("session.clipboard_image"),
        ClipboardImageTask {
            webview: trigger.event().page,
        },
        PendingClipboardImage,
    ));
    if let Some(wake) = &wake {
        wake.0.wake_by_ref();
    }
}

fn drain_clipboard_tasks(
    tasks: Populated<
        (
            Entity,
            &ClipboardImageTask,
            Option<&ClipboardImageOutcome>,
            Option<&BlockingTaskFailed<ClipboardImageOutcome>>,
        ),
        Or<(
            With<ClipboardImageOutcome>,
            With<BlockingTaskFailed<ClipboardImageOutcome>>,
        )>,
    >,
    mut commands: Commands,
) {
    for (entity, pending, outcome, _) in &tasks {
        if let Some(ClipboardImageOutcome(Some(path))) = outcome {
            commands.trigger(SpawnAttachmentTask {
                webview: pending.webview,
                delivery: ChatAttachmentDelivery::Selected,
                paths: vec![path.clone()],
            });
        }
        commands.entity(entity).despawn();
    }
}

fn drain_list_tasks(
    tasks: Populated<
        (
            Entity,
            &ChatMediaListTask,
            Option<&ChatMediaListOutcome>,
            Option<&BlockingTaskFailed<ChatMediaListOutcome>>,
        ),
        Or<(
            With<ChatMediaListOutcome>,
            With<BlockingTaskFailed<ChatMediaListOutcome>>,
        )>,
    >,
    mut projections: Query<&mut ChatMediaProjection, With<SessionView>>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    for (entity, pending, outcome, _) in &tasks {
        let Some(ChatMediaListOutcome(entries)) = outcome else {
            commands.entity(entity).despawn();
            continue;
        };
        if let Ok(mut projection) = projections.get_mut(pending.webview) {
            if projection.0.request_id != entries.request_id || projection.0.query != entries.query
            {
                commands.entity(entity).despawn();
                continue;
            }
            projection.0.entries.clone_from(&entries.entries);
            projection.0.loading = false;
            commands.trigger(
                vmux_ecs::UiStateWrite::<vmux_session::state::ChatUiState>::from_event(
                    pending.webview,
                    &projection.0,
                ),
            );
        } else {
            commands.trigger(vmux_ecs::UiStateWrite::<
                vmux_api::command_bar::CommandBarUiState,
            >::from_event(pending.webview, entries));
        }
        if entries
            .entries
            .iter()
            .any(|entry| !entry.is_dir && entry.mime_type.starts_with("image/"))
        {
            commands.spawn((
                OperationBundle::named("session.media_preview"),
                ChatMediaPreviewTask {
                    webview: pending.webview,
                },
                PendingChatMediaPreview(entries.clone()),
            ));
            if let Some(wake) = &wake {
                wake.0.wake_by_ref();
            }
        }
        commands.entity(entity).despawn();
    }
}

fn drain_preview_tasks(
    tasks: Populated<
        (
            Entity,
            &ChatMediaPreviewTask,
            Option<&ChatMediaPreviewOutcome>,
            Option<&BlockingTaskFailed<ChatMediaPreviewOutcome>>,
        ),
        Or<(
            With<ChatMediaPreviewOutcome>,
            With<BlockingTaskFailed<ChatMediaPreviewOutcome>>,
        )>,
    >,
    mut projections: Query<&mut ChatMediaProjection, With<SessionView>>,
    mut commands: Commands,
) {
    for (entity, pending, outcome, _) in &tasks {
        if let Some(ChatMediaPreviewOutcome(entries)) = outcome {
            if let Ok(mut projection) = projections.get_mut(pending.webview) {
                if projection.0.request_id == entries.request_id
                    && projection.0.query == entries.query
                {
                    projection.0.entries.clone_from(&entries.entries);
                    projection.0.loading = false;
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
                >::from_event(pending.webview, entries));
            }
        }
        commands.entity(entity).despawn();
    }
}

#[cfg(test)]
mod tests;
