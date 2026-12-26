use std::collections::HashSet;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::session::history::{
    Committed as HistoryCommitted, Read as HistoryRead, Received as HistoryReceived,
    Versions as HistoryVersions,
};
use vmux_ecs::session::{SessionId, TranscriptLoading};
use vmux_ecs::{EntityTarget, PipelinePlugin, PresentSet};
use vmux_job::BlockingTaskFailed;

use super::HistoryPhase;
use crate::host::external::conversation::ReadResult;
use crate::host::external::state::{
    ConversationCursor, ConversationFile, ConversationLoadPending, ConversationLoadRevision,
    ConversationReadOutcome, ConversationReadReady, ConversationRefreshRequested,
    ConversationRevision, ConversationWatchPaths, FailedConversationRead,
};

pub(super) struct FinishPlugin;

impl bevy_app::prelude::Plugin for FinishPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(PipelinePlugin)
            .add_systems(Update, finish.in_set(HistoryPhase::Finish))
            .add_systems(
                PostUpdate,
                (commit_pages, commit).chain().in_set(PresentSet::Layout),
            );
    }
}

fn finish(
    mut tasks: Populated<
        (
            Entity,
            &ConversationLoadRevision,
            Option<&mut ConversationReadOutcome>,
            Option<&BlockingTaskFailed<ConversationReadOutcome>>,
        ),
        Or<(
            With<ConversationReadOutcome>,
            With<BlockingTaskFailed<ConversationReadOutcome>>,
        )>,
    >,
    mut received: MessageWriter<HistoryReceived>,
    mut commands: Commands,
) {
    for (operation, revision, outcome, failed) in &mut tasks {
        let result = match (outcome, failed) {
            (Some(mut outcome), _) => outcome
                .0
                .take()
                .unwrap_or_else(|| Err("provider history result consumed".into())),
            (None, Some(_)) => Err("provider history worker panicked".into()),
            (None, None) => continue,
        };
        let mut read = match result {
            Ok(read) => read,
            Err(error) => {
                let mut read = ReadResult::empty(None);
                read.history.error = Some(error);
                read
            }
        };
        read.history.operation = operation;
        read.history.updated_at = revision.0;
        received.write(read.history);
        commands
            .entity(operation)
            .remove::<(
                ConversationLoadRevision,
                ConversationReadOutcome,
                BlockingTaskFailed<ConversationReadOutcome>,
            )>()
            .insert(ConversationReadReady {
                revision: revision.0,
                path: read.path,
                watch_paths: read.watch_paths,
                cursor: read.cursor,
                complete: read.complete,
            });
    }
}

fn commit_pages(
    mut completed: PopulatedMessageReader<HistoryCommitted>,
    reads: Query<(
        &ChildOf,
        Option<&HistoryRead>,
        &vmux_ecs::session::history::Page,
    )>,
    mut sessions: Query<(
        Option<&EntityTarget<HistoryRead>>,
        Option<&mut vmux_ecs::session::history::Window>,
        Option<&SessionId>,
    )>,
    versions: HistoryVersions,
    mut more: MessageWriter<vmux_ecs::session::history::MoreRequest>,
    mut commands: Commands,
) {
    let mut handled = HashSet::new();
    for completed in completed.read() {
        let operation = completed.operation;
        if !handled.insert(operation) {
            continue;
        }
        let Ok((parent, read, page)) = reads.get(operation) else {
            continue;
        };
        let session = parent.parent();
        let Ok((pending, window, session_id)) = sessions.get_mut(session) else {
            commands.entity(operation).despawn();
            continue;
        };
        let current = pending
            .is_some_and(|pending| vmux_ecs::EntityTargetOps(*pending).entity() == operation);
        if let Some(mut window) = window {
            let owns = window.generation == page.generation && window.request_id == page.request_id;
            if (current || pending.is_none()) && owns {
                window.loading = false;
            }
            if current
                && owns
                && matches!(completed.result, Ok(true))
                && window.has_older
                && read.is_some_and(|read| {
                    versions.matches(session, read) && versions.unchanged(session, read)
                })
                && let Some(id) = session_id
            {
                more.write(vmux_ecs::session::history::MoreRequest {
                    session: id.clone(),
                    generation: window.generation,
                });
            }
        }
        if current {
            commands
                .entity(session)
                .remove::<(ConversationLoadPending, EntityTarget<HistoryRead>)>();
            if let Err(error) = &completed.result {
                tracing::warn!("failed to read older provider history: {error}");
            }
        }
        commands.entity(operation).despawn();
    }
}

fn commit(
    mut completed: PopulatedMessageReader<HistoryCommitted>,
    reads: Query<
        (
            &ChildOf,
            Option<&HistoryRead>,
            Option<&ConversationReadReady>,
            Has<FailedConversationRead>,
        ),
        Without<vmux_ecs::session::history::Page>,
    >,
    sessions: Query<(
        Option<&EntityTarget<HistoryRead>>,
        Option<&ConversationFile>,
        Option<&ConversationWatchPaths>,
    )>,
    versions: HistoryVersions,
    mut commands: Commands,
) {
    let mut handled = HashSet::new();
    for completed in completed.read() {
        let operation = completed.operation;
        if !handled.insert(operation) {
            continue;
        }
        let Ok((parent, read, ready, failed)) = reads.get(operation) else {
            continue;
        };
        let session = parent.parent();
        let Ok((pending, file, watched)) = sessions.get(session) else {
            commands.entity(operation).despawn();
            continue;
        };
        let current = pending
            .is_some_and(|pending| vmux_ecs::EntityTargetOps(*pending).entity() == operation);
        if !current {
            commands.entity(operation).despawn();
            continue;
        }
        let source_matches = read.is_some_and(|read| versions.matches(session, read));
        commands
            .entity(session)
            .remove::<(ConversationLoadPending, EntityTarget<HistoryRead>)>();
        match &completed.result {
            Ok(true) if source_matches => {
                if let Some(ready) = ready {
                    if let Some(path) = &ready.path
                        && !file.is_some_and(|file| &file.0 == path)
                    {
                        commands
                            .entity(session)
                            .insert(ConversationFile(path.clone()));
                    }
                    if !ready.watch_paths.is_empty()
                        && !watched.is_some_and(|paths| paths.0 == ready.watch_paths)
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
