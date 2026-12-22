use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{CreatedAt, EntityTarget, JobWake};
use vmux_job::{BlockingRuntime, Job};
use vmux_session::history::{Read as HistoryRead, Versions as HistoryVersions};
use vmux_session::provider::Entries as ProviderEntries;
use vmux_session::{
    ProviderKind, ProviderSessionId, RunState, Session, SessionDuplicate, SessionId,
    TranscriptLoading, Transcripts,
};

use super::{ConversationReadJob, HistoryPhase};
use crate::host::external::state::{
    ConversationCursor, ConversationFile, ConversationLoadPending, ConversationLoadTask,
    ConversationRefreshRequested, FailedConversationRead, FailedConversationReadRequested,
    NativeReaders,
};
use crate::host::external::{ConversationSource, SourcePaths};

pub(super) struct QueuePlugin;

impl bevy_app::prelude::Plugin for QueuePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (initial, failed, refreshes)
                .chain()
                .in_set(HistoryPhase::Queue),
        );
    }
}

fn initial(
    paths: Single<&SourcePaths>,
    entries: ProviderEntries,
    sessions: Query<
        (
            Entity,
            &SessionId,
            &ProviderKind,
            &ProviderSessionId,
            &CreatedAt,
            Option<&ConversationRefreshRequested>,
            Option<&ConversationCursor>,
        ),
        (
            With<Session>,
            With<TranscriptLoading>,
            Without<ConversationLoadPending>,
            Without<SessionDuplicate>,
        ),
    >,
    transcripts: Transcripts,
    native: Option<Res<NativeReaders>>,
    files: Query<&ConversationFile>,
    versions: HistoryVersions,
    workers: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (session, _sid, kind, provider_sid, created_at, requested, cursor) in &sessions {
        if kind.0.starts_with("acp:") {
            continue;
        }
        if !transcripts.get(session).messages.is_empty() {
            commands.entity(session).remove::<TranscriptLoading>();
            continue;
        }
        if entries.get(&kind.0, &provider_sid.0).is_none() {
            commands.entity(session).remove::<TranscriptLoading>();
            continue;
        }
        let Some(source) = ConversationSource::new(kind, provider_sid, created_at.0) else {
            commands.entity(session).remove::<TranscriptLoading>();
            continue;
        };
        let revision = requested.map_or_else(
            || {
                entries
                    .get(&kind.0, &provider_sid.0)
                    .map_or(0, |source| source.updated_at.0)
            },
            |requested| requested.0,
        );
        let cursor = cursor.map(|cursor| cursor.0);
        let native = native
            .as_ref()
            .map(|native| (**native).clone())
            .unwrap_or_default();
        let hint = files.get(session).ok().map(|file| file.0.clone());
        let known = versions.file(session);
        let paths = paths.clone();
        let Some(read) = versions.capture(session, false) else {
            continue;
        };
        let Some(task) = workers.spawn_long(
            vmux_ecs::JobWakeOps::optional_waker(wake.as_deref()),
            move || {
                ConversationReadJob {
                    source,
                    paths,
                    cursor,
                    native,
                    hint,
                    known,
                }
                .run()
            },
        ) else {
            continue;
        };
        commands
            .entity(session)
            .insert(ConversationLoadPending)
            .remove::<ConversationRefreshRequested>();
        let operation = commands.spawn((
            ChildOf(session),
            read,
            ConversationLoadTask { revision, task },
        ));
        let operation = operation.id();
        commands
            .entity(session)
            .insert(EntityTarget::<HistoryRead>::new(operation));
    }
}

fn failed(
    paths: Option<Single<&SourcePaths>>,
    sessions: Query<
        (
            Entity,
            &SessionId,
            &ProviderKind,
            &ProviderSessionId,
            &CreatedAt,
            &RunState,
            Option<&ConversationCursor>,
        ),
        (
            With<Session>,
            Or<(Changed<RunState>, With<FailedConversationReadRequested>)>,
            Without<ConversationLoadPending>,
            Without<SessionDuplicate>,
        ),
    >,
    native: Option<Res<NativeReaders>>,
    files: Query<&ConversationFile>,
    versions: HistoryVersions,
    workers: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    if sessions.is_empty() {
        return;
    }
    let paths = match paths {
        Some(paths) => paths.into_inner().clone(),
        None => {
            let Some(paths) = SourcePaths::current() else {
                return;
            };
            paths
        }
    };
    for (session, _sid, kind, provider_sid, created_at, state, cursor) in &sessions {
        if !matches!(state, RunState::Errored) {
            commands
                .entity(session)
                .remove::<FailedConversationReadRequested>();
            continue;
        }
        let Some(source) = ConversationSource::for_failed(kind, provider_sid, created_at.0) else {
            continue;
        };
        let native = native
            .as_ref()
            .map(|native| (**native).clone())
            .unwrap_or_default();
        let hint = files.get(session).ok().map(|file| file.0.clone());
        let known = versions.file(session);
        let paths = paths.clone();
        let cursor = cursor.map(|cursor| cursor.0);
        let Some(read) = versions.capture(session, true) else {
            continue;
        };
        let Some(task) = workers.spawn_long(
            vmux_ecs::JobWakeOps::optional_waker(wake.as_deref()),
            move || {
                ConversationReadJob {
                    source,
                    paths,
                    cursor,
                    native,
                    hint,
                    known,
                }
                .run()
            },
        ) else {
            commands
                .entity(session)
                .insert(FailedConversationReadRequested);
            continue;
        };
        commands
            .entity(session)
            .insert(ConversationLoadPending)
            .remove::<FailedConversationReadRequested>();
        let mut operation = commands.spawn((
            ChildOf(session),
            read,
            ConversationLoadTask {
                revision: created_at.0,
                task,
            },
        ));
        operation.insert(FailedConversationRead);
        let operation = operation.id();
        commands
            .entity(session)
            .insert(EntityTarget::<HistoryRead>::new(operation));
    }
}

fn refreshes(
    paths: Single<&SourcePaths>,
    sessions: Query<
        (
            Entity,
            &SessionId,
            &ProviderKind,
            &ProviderSessionId,
            &CreatedAt,
            &ConversationRefreshRequested,
            Option<&ConversationCursor>,
        ),
        (
            With<Session>,
            Without<TranscriptLoading>,
            Without<ConversationLoadPending>,
            Without<SessionDuplicate>,
        ),
    >,
    native: Option<Res<NativeReaders>>,
    files: Query<&ConversationFile>,
    versions: HistoryVersions,
    workers: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (session, _sid, kind, provider_sid, created_at, requested, cursor) in &sessions {
        let Some(source) = ConversationSource::new(kind, provider_sid, created_at.0) else {
            commands
                .entity(session)
                .remove::<ConversationRefreshRequested>();
            continue;
        };
        let revision = requested.0;
        let cursor = cursor.map(|cursor| cursor.0);
        let native = native
            .as_ref()
            .map(|native| (**native).clone())
            .unwrap_or_default();
        let hint = files.get(session).ok().map(|file| file.0.clone());
        let known = versions.file(session);
        let paths = paths.clone();
        let Some(read) = versions.capture(session, false) else {
            continue;
        };
        let Some(task) = workers.spawn_long(
            vmux_ecs::JobWakeOps::optional_waker(wake.as_deref()),
            move || {
                ConversationReadJob {
                    source,
                    paths,
                    cursor,
                    native,
                    hint,
                    known,
                }
                .run()
            },
        ) else {
            continue;
        };
        commands
            .entity(session)
            .insert(ConversationLoadPending)
            .remove::<ConversationRefreshRequested>();
        let operation = commands.spawn((
            ChildOf(session),
            read,
            ConversationLoadTask { revision, task },
        ));
        let operation = operation.id();
        commands
            .entity(session)
            .insert(EntityTarget::<HistoryRead>::new(operation));
    }
}
