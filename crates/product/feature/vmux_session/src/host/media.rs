use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_tasks::{IoTaskPool, Task};
use std::path::PathBuf;
use vmux_job::Job;

use attachments::AttachmentsPlugin;
pub use attachments::ChatAttachmentHydrationRequest;
pub(crate) use hydration::AttachmentMedia;
use hydration::AttachmentTasks;
#[cfg(test)]
use hydration::ChatAttachmentTask;
#[cfg(test)]
use jobs::ClipboardTiff;
use jobs::{ChatMediaListJob, ChatMediaPreviewJob, ClipboardImageJob};
use search::ComposerFileQuery;

#[cfg(test)]
use super::session::ChatAttachmentProjection;
use super::session::{ChatMediaProjection, SessionView, SessionViews};
use crate as vmux_session;
use crate::event::{
    ChatAttachPaths, ChatMediaEntries, ChatMediaListRequest, ChatMediaQueryRequest, ChatPasteMedia,
    ChatPickFiles, ChatRemoveAttachment,
};
#[cfg(test)]
use crate::event::{ChatAttachment, ChatItem, ChatMediaEntry};
use vmux_ecs::{Cwd, OperationBundle, OperationState, OperationTarget};
use vmux_window::dialog::{FilePickRequest, FilePickResult, NativeDialogPlugin, NativeDialogSet};

pub(crate) mod attachments;
pub(crate) mod hydration;
mod jobs;
pub(crate) mod search;
pub(crate) mod video;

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

fn list_request(
    trigger: On<vmux_ecs::UiEvent<ChatMediaListRequest>>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    let request = trigger.event().payload.clone();
    let waker = wake.as_deref().map(|wake| wake.0.clone());
    let task = IoTaskPool::get().spawn(async move {
        let entries = ChatMediaListJob {
            request_id: request.request_id,
            query: request.query,
        }
        .run();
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
    let wake = wake
        .as_deref()
        .map(|wake: &vmux_ecs::JobWake| wake.0.clone());
    let task = IoTaskPool::get().spawn(async move {
        let result = ComposerFileQuery::new(request_id, root, query).run();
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
    let Some(path) = ClipboardImageJob.run() else {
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
            >::from_event(pending.webview, &entries));
        }
        if entries
            .entries
            .iter()
            .any(|entry| !entry.is_dir && entry.mime_type.starts_with("image/"))
        {
            let wake = wake
                .as_deref()
                .map(|wake: &vmux_ecs::JobWake| wake.0.clone());
            let task = IoTaskPool::get().spawn(async move {
                let result = ChatMediaPreviewJob(entries).run();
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
            if projection.0.request_id == entries.request_id && projection.0.query == entries.query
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
            >::from_event(pending.webview, &entries));
        }
        commands.entity(entity).despawn();
    }
}

#[cfg(test)]
mod tests;
