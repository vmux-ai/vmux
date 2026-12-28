use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_contract::session::history::{Read as HistoryRead, Versions as HistoryVersions};
use vmux_contract::session::provider::Entries as ProviderEntries;
use vmux_contract::session::{
    ProviderKind, ProviderSessionId, RunState, Session, SessionDuplicate, SessionId, Transcripts,
};
use vmux_ecs::{CreatedAt, EntityTarget, Loading};
use vmux_job::{BlockingRuntime, BlockingTaskAttempt, JobWake, Lane};

use super::{ConversationReadJob, HistoryPhase};
use crate::host::acp::environment::{AcpEnvConfig, ProcessAcpEnv};
use crate::host::external::state::{
    ConversationCursor, ConversationFile, ConversationLoadPending, ConversationLoadRevision,
    ConversationReadOutcome, ConversationRefreshRequested, FailedConversationRead,
    FailedReadRequested, NativeReaders,
};
use crate::host::external::{ConversationSource, SourcePaths};

pub(super) struct QueuePlugin;

impl Plugin for QueuePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (clear_loaded, initial, failed, refreshes)
                .chain()
                .in_set(HistoryPhase::Queue),
        );
    }
}

fn clear_loaded(
    _paths: Single<&SourcePaths>,
    entries: ProviderEntries,
    sessions: Populated<
        (Entity, &ProviderKind, &ProviderSessionId, &CreatedAt),
        (
            With<Session>,
            With<SessionId>,
            With<Loading>,
            Without<ConversationLoadPending>,
            Without<SessionDuplicate>,
        ),
    >,
    transcripts: Transcripts,
    mut commands: Commands,
) {
    for (session, kind, provider_sid, created_at) in &sessions {
        if kind.0.starts_with("acp:") {
            continue;
        }
        if !transcripts.get(session).messages.is_empty()
            || entries.get(&kind.0, &provider_sid.0).is_none()
            || ConversationSource::new(kind, provider_sid, created_at.0).is_none()
        {
            commands.entity(session).remove::<Loading>();
        }
    }
}

fn initial(
    sources: Query<
        (Option<&SourcePaths>, Option<&NativeReaders>),
        Or<(With<SourcePaths>, With<NativeReaders>)>,
    >,
    entries: ProviderEntries,
    sessions: Query<
        (
            Entity,
            &ProviderKind,
            &ProviderSessionId,
            &CreatedAt,
            Option<&ConversationRefreshRequested>,
            Option<&ConversationCursor>,
            Option<&ConversationFile>,
        ),
        (
            With<Session>,
            With<SessionId>,
            With<Loading>,
            Without<ConversationLoadPending>,
            Without<SessionDuplicate>,
        ),
    >,
    env: Option<Res<AcpEnvConfig>>,
    versions: HistoryVersions,
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let Some(paths) = sources.iter().find_map(|(paths, _)| paths) else {
        return;
    };
    let native_readers = sources.iter().find_map(|(_, native)| native);
    let vibe_session_root = env
        .as_deref()
        .and_then(|env| env.mistral_vibe_session_root.clone());
    for (session, kind, provider_sid, created_at, requested, cursor, file) in &sessions {
        if kind.0.starts_with("acp:") {
            continue;
        }
        let Some(source) = ConversationSource::new(kind, provider_sid, created_at.0) else {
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
        let native = native_readers.cloned().unwrap_or_default();
        let hint = file.map(|file| file.0.clone());
        let known = versions.file(session);
        let paths = paths.clone();
        let vibe_session_root = vibe_session_root.clone();
        let Some(read) = versions.capture(session, false) else {
            continue;
        };
        let operation = commands.spawn_empty().id();
        if BlockingTaskAttempt::try_from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            operation,
            Lane::Long,
            move |_| {
                ConversationReadOutcome(Some(
                    crate::host::external::conversation::ReadResult::try_from(
                        ConversationReadJob {
                            source,
                            paths,
                            vibe_session_root,
                            cursor,
                            native,
                            hint,
                            known,
                        },
                    ),
                ))
            },
        ))
        .is_err()
        {
            commands.entity(operation).despawn();
            continue;
        }
        commands
            .entity(session)
            .insert((
                ConversationLoadPending,
                EntityTarget::<HistoryRead>::new(operation),
            ))
            .remove::<ConversationRefreshRequested>();
        commands.entity(operation).insert((
            ChildOf(session),
            read,
            ConversationLoadRevision(revision),
        ));
    }
}

fn failed(
    paths: Option<Single<&SourcePaths>>,
    sessions: Populated<
        (
            Entity,
            &ProviderKind,
            &ProviderSessionId,
            &CreatedAt,
            &RunState,
            Option<&ConversationCursor>,
            Option<&ConversationFile>,
        ),
        (
            With<Session>,
            With<SessionId>,
            Or<(Changed<RunState>, With<FailedReadRequested>)>,
            Without<ConversationLoadPending>,
            Without<SessionDuplicate>,
        ),
    >,
    native: Option<Single<&NativeReaders>>,
    env: Option<Res<AcpEnvConfig>>,
    versions: HistoryVersions,
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let resolved_env = env
        .as_deref()
        .cloned()
        .unwrap_or_else(|| AcpEnvConfig::from(ProcessAcpEnv));
    let paths = match paths {
        Some(paths) => paths.into_inner().clone(),
        None => {
            let Ok(paths) = SourcePaths::try_from(&resolved_env) else {
                return;
            };
            paths
        }
    };
    let vibe_session_root = resolved_env.mistral_vibe_session_root;
    for (session, kind, provider_sid, created_at, state, cursor, file) in &sessions {
        if !matches!(state, RunState::Errored) {
            commands.entity(session).remove::<FailedReadRequested>();
            continue;
        }
        let Some(source) = ConversationSource::for_failed(kind, provider_sid, created_at.0) else {
            continue;
        };
        let native = native
            .as_deref()
            .map(|native| (*native).clone())
            .unwrap_or_default();
        let hint = file.map(|file| file.0.clone());
        let known = versions.file(session);
        let paths = paths.clone();
        let vibe_session_root = vibe_session_root.clone();
        let cursor = cursor.map(|cursor| cursor.0);
        let Some(read) = versions.capture(session, true) else {
            continue;
        };
        let operation = commands.spawn_empty().id();
        if BlockingTaskAttempt::try_from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            operation,
            Lane::Long,
            move |_| {
                ConversationReadOutcome(Some(
                    crate::host::external::conversation::ReadResult::try_from(
                        ConversationReadJob {
                            source,
                            paths,
                            vibe_session_root,
                            cursor,
                            native,
                            hint,
                            known,
                        },
                    ),
                ))
            },
        ))
        .is_err()
        {
            commands.entity(operation).despawn();
            commands.entity(session).insert(FailedReadRequested);
            continue;
        }
        commands
            .entity(session)
            .insert((
                ConversationLoadPending,
                EntityTarget::<HistoryRead>::new(operation),
            ))
            .remove::<FailedReadRequested>();
        commands.entity(operation).insert((
            ChildOf(session),
            read,
            ConversationLoadRevision(created_at.0),
            FailedConversationRead,
        ));
    }
}

fn refreshes(
    paths: Single<&SourcePaths>,
    sessions: Query<
        (
            Entity,
            &ProviderKind,
            &ProviderSessionId,
            &CreatedAt,
            &ConversationRefreshRequested,
            Option<&ConversationCursor>,
            Option<&ConversationFile>,
        ),
        (
            With<Session>,
            With<SessionId>,
            Without<Loading>,
            Without<ConversationLoadPending>,
            Without<SessionDuplicate>,
        ),
    >,
    native: Option<Single<&NativeReaders>>,
    env: Option<Res<AcpEnvConfig>>,
    versions: HistoryVersions,
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let vibe_session_root = env
        .as_deref()
        .and_then(|env| env.mistral_vibe_session_root.clone());
    for (session, kind, provider_sid, created_at, requested, cursor, file) in &sessions {
        let Some(source) = ConversationSource::new(kind, provider_sid, created_at.0) else {
            commands
                .entity(session)
                .remove::<ConversationRefreshRequested>();
            continue;
        };
        let revision = requested.0;
        let cursor = cursor.map(|cursor| cursor.0);
        let native = native
            .as_deref()
            .map(|native| (*native).clone())
            .unwrap_or_default();
        let hint = file.map(|file| file.0.clone());
        let known = versions.file(session);
        let paths = paths.clone();
        let vibe_session_root = vibe_session_root.clone();
        let Some(read) = versions.capture(session, false) else {
            continue;
        };
        let operation = commands.spawn_empty().id();
        if BlockingTaskAttempt::try_from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            operation,
            Lane::Long,
            move |_| {
                ConversationReadOutcome(Some(
                    crate::host::external::conversation::ReadResult::try_from(
                        ConversationReadJob {
                            source,
                            paths,
                            vibe_session_root,
                            cursor,
                            native,
                            hint,
                            known,
                        },
                    ),
                ))
            },
        ))
        .is_err()
        {
            commands.entity(operation).despawn();
            continue;
        }
        commands
            .entity(session)
            .insert((
                ConversationLoadPending,
                EntityTarget::<HistoryRead>::new(operation),
            ))
            .remove::<ConversationRefreshRequested>();
        commands.entity(operation).insert((
            ChildOf(session),
            read,
            ConversationLoadRevision(revision),
        ));
    }
}
