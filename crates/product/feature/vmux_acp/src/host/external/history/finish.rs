use std::collections::HashSet;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{EntityTarget, PipelinePlugin, PresentSet};
use vmux_session::history::{
    Committed as HistoryCommitted, Read as HistoryRead, Received as HistoryReceived,
    Versions as HistoryVersions,
};
use vmux_session::{SessionId, TranscriptLoading};

use super::HistoryPhase;
use crate::host::external::conversation::ReadResult;
use crate::host::external::state::{
    ConversationCursor, ConversationFile, ConversationLoadPending, ConversationLoadTask,
    ConversationReadReady, ConversationRefreshRequested, ConversationRevision,
    ConversationWatchPaths, FailedConversationRead,
};

pub(super) struct FinishPlugin;

impl bevy_app::prelude::Plugin for FinishPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(PipelinePlugin)
            .add_systems(Update, finish.in_set(HistoryPhase::Finish))
            .add_systems(PostUpdate, commit.in_set(PresentSet::Layout));
    }
}

fn finish(
    mut tasks: Query<(Entity, &mut ConversationLoadTask)>,
    mut received: MessageWriter<HistoryReceived>,
    mut commands: Commands,
) {
    for (operation, mut task) in &mut tasks {
        let Some(result) = task.task.poll() else {
            continue;
        };
        let result = result.unwrap_or_else(|_| Err("provider history worker panicked".into()));
        let mut read = match result {
            Ok(read) => read,
            Err(error) => {
                let mut read = ReadResult::empty(None);
                read.history.error = Some(error);
                read
            }
        };
        read.history.operation = operation;
        read.history.updated_at = task.revision;
        received.write(read.history);
        commands
            .entity(operation)
            .remove::<ConversationLoadTask>()
            .insert(ConversationReadReady {
                revision: task.revision,
                path: read.path,
                watch_paths: read.watch_paths,
                cursor: read.cursor,
                complete: read.complete,
            });
    }
}

fn commit(
    mut completed: MessageReader<HistoryCommitted>,
    reads: Query<(
        &ChildOf,
        Option<&HistoryRead>,
        Option<&ConversationReadReady>,
        Has<FailedConversationRead>,
        Option<&vmux_session::history::Page>,
    )>,
    pending: Query<&EntityTarget<HistoryRead>>,
    versions: HistoryVersions,
    files: Query<&ConversationFile>,
    watched: Query<&ConversationWatchPaths>,
    mut windows: Query<&mut vmux_session::history::Window>,
    mut more: MessageWriter<vmux_session::history::MoreRequest>,
    sessions: Query<&SessionId>,
    mut commands: Commands,
) {
    let mut handled = HashSet::new();
    for completed in completed.read() {
        let operation = completed.operation;
        if !handled.insert(operation) {
            continue;
        }
        let Ok((parent, read, ready, failed, page)) = reads.get(operation) else {
            continue;
        };
        let session = parent.parent();
        let current = pending
            .get(session)
            .is_ok_and(|pending| vmux_ecs::EntityTargetOps(*pending).entity() == operation);
        if let Some(page) = page
            && let Ok(mut window) = windows.get_mut(session)
        {
            let owns = window.generation == page.generation && window.request_id == page.request_id;
            if current || pending.get(session).is_err() {
                vmux_session::history::WindowMut(&mut window).finish(*page);
            }
            if current
                && owns
                && matches!(completed.result, Ok(true))
                && window.has_older
                && read.is_some_and(|read| {
                    versions.matches(session, read) && versions.unchanged(session, read)
                })
                && let Ok(id) = sessions.get(session)
            {
                more.write(vmux_session::history::MoreRequest {
                    session: id.clone(),
                    generation: window.generation,
                });
            }
        }
        if !current {
            commands.entity(operation).despawn();
            continue;
        }
        let source_matches = read.is_some_and(|read| versions.matches(session, read));
        commands
            .entity(session)
            .remove::<(ConversationLoadPending, EntityTarget<HistoryRead>)>();
        if page.is_some() {
            if let Err(error) = &completed.result {
                tracing::warn!("failed to read older provider history: {error}");
            }
            commands.entity(operation).despawn();
            continue;
        }
        match &completed.result {
            Ok(true) if source_matches => {
                if let Some(ready) = ready {
                    if let Some(path) = &ready.path
                        && !files.get(session).is_ok_and(|file| &file.0 == path)
                    {
                        commands
                            .entity(session)
                            .insert(ConversationFile(path.clone()));
                    }
                    if !ready.watch_paths.is_empty()
                        && !watched
                            .get(session)
                            .is_ok_and(|paths| paths.0 == ready.watch_paths)
                    {
                        commands
                            .entity(session)
                            .insert(ConversationWatchPaths(ready.watch_paths.clone()));
                    }
                    commands.entity(session).insert((
                        ConversationCursor(ready.cursor),
                        ConversationRevision(ready.revision),
                    ));
                    if !ready.complete {
                        commands
                            .entity(session)
                            .insert(ConversationRefreshRequested(ready.revision));
                    }
                }
                commands.entity(session).remove::<TranscriptLoading>();
            }
            Ok(true) => {}
            Ok(false) if source_matches => {
                if !failed && versions.has_events(session) {
                    commands.entity(session).remove::<TranscriptLoading>();
                }
            }
            Ok(false) => {}
            Err(error) if source_matches => {
                tracing::warn!("failed to read provider conversation: {error}");
                commands.entity(session).remove::<TranscriptLoading>();
            }
            Err(_) => {}
        }
        commands.entity(operation).despawn();
    }
}
