use std::collections::HashSet;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_contract::session::history::{Read as HistoryRead, Versions as HistoryVersions};
use vmux_contract::session::surface::{SessionView, SessionViews};
use vmux_contract::session::{
    ConversationAppendReceived, ProviderKind, ProviderSessionId, ProviderSessionKey, RunState,
    Session, SessionDuplicate, SessionId, SnapshotReceived,
};
use vmux_ecs::page::PageReady;
use vmux_ecs::{CreatedAt, EntityTarget, Loading, SessionSet};
use vmux_job::{BlockingRuntime, BlockingTaskAttempt, BlockingTaskPlugin, JobWake, Lane};

pub(super) use self::jobs::{ConversationBeforeJob, ConversationReadJob};
use super::state::{
    ConversationCursor, ConversationFile, ConversationLoadPending, ConversationLoadRevision,
    ConversationReadOutcome, ConversationRevision, ConversationSourceScope, ConversationWatchPaths,
    FailedReadRequested,
};
use super::{ConversationSource, ExternalPhase};

mod finish;
mod jobs;
mod queue;

pub(super) struct HistoryReadPlugin;

impl Plugin for HistoryReadPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            BlockingTaskPlugin::<ConversationReadOutcome>::default(),
            queue::QueuePlugin,
            finish::FinishPlugin,
        ))
        .add_message::<SnapshotReceived>()
        .add_message::<ConversationAppendReceived>()
        .add_message::<vmux_contract::session::OperationReceived>()
        .configure_sets(
            Update,
            (
                HistoryPhase::Start,
                HistoryPhase::Queue,
                HistoryPhase::Finish,
            )
                .chain()
                .after(ExternalPhase::RefreshConversations)
                .after(SessionSet::HistoryPrepare)
                .before(SessionSet::HistoryReady),
        )
        .add_systems(
            Update,
            (reset_source, cancel_pages, start_reads)
                .chain()
                .in_set(HistoryPhase::Start),
        );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum HistoryPhase {
    Start,
    Queue,
    Finish,
}

fn reset_source(
    sessions: Populated<
        (
            Entity,
            &ProviderKind,
            &ProviderSessionId,
            Option<&ConversationSourceScope>,
            Option<&RunState>,
        ),
        With<Session>,
    >,
    mut commands: Commands,
) {
    for (session, kind, provider, scope, state) in &sessions {
        if scope.is_some_and(|scope| &scope.0.kind == kind && &scope.0.id == provider) {
            continue;
        }
        commands
            .entity(session)
            .insert(ConversationSourceScope(ProviderSessionKey::new(
                kind.clone(),
                provider.clone(),
            )))
            .remove::<(
                ConversationCursor,
                ConversationFile,
                ConversationWatchPaths,
                ConversationRevision,
                vmux_contract::session::history::Window,
            )>();
        if matches!(state, Some(RunState::Errored)) {
            commands.entity(session).insert(FailedReadRequested);
        }
    }
}

fn cancel_pages(
    views: Query<
        Entity,
        (
            With<SessionView>,
            With<PageReady>,
            Without<vmux_contract::layout::surface::SurfaceBlocked>,
        ),
    >,
    bindings: SessionViews,
    reads: Query<(Entity, &ChildOf, &vmux_contract::session::history::Page)>,
    targets: Query<&EntityTarget<HistoryRead>>,
    mut windows: Query<&mut vmux_contract::session::history::Window>,
    mut commands: Commands,
) {
    let mut visible = HashSet::new();
    for view in &views {
        if let Some(session) = bindings.session(view) {
            visible.insert(session);
        }
    }
    for (operation, parent, page) in &reads {
        let session = parent.parent();
        if visible.contains(&session) {
            continue;
        }
        if let Ok(mut window) = windows.get_mut(session)
            && (window.generation, window.request_id) == (page.generation, page.request_id)
        {
            window.loading = false;
        }
        if targets
            .get(session)
            .is_ok_and(|target| vmux_ecs::EntityTargetOps(*target).entity() == operation)
        {
            commands
                .entity(session)
                .remove::<(EntityTarget<HistoryRead>, ConversationLoadPending)>();
        }
        commands.entity(operation).despawn();
    }
}

fn start_reads(
    mut requests: MessageReader<vmux_contract::session::history::MoreRequest>,
    views: Query<
        Entity,
        (
            With<SessionView>,
            With<PageReady>,
            Without<vmux_contract::layout::surface::SurfaceBlocked>,
        ),
    >,
    bindings: SessionViews,
    mut sessions: Query<
        (
            Entity,
            &SessionId,
            &ProviderKind,
            &ProviderSessionId,
            &CreatedAt,
            &ConversationFile,
            &mut vmux_contract::session::history::Window,
        ),
        (
            With<Session>,
            Without<Loading>,
            Without<ConversationLoadPending>,
            Without<SessionDuplicate>,
        ),
    >,
    versions: HistoryVersions,
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let mut visible = HashSet::new();
    for view in &views {
        if let Some(session) = bindings.session(view) {
            visible.insert(session);
        }
    }
    for request in requests.read() {
        let Some((session, _, kind, provider, created, file, mut window)) =
            sessions.iter_mut().find(|(session, id, _, _, _, _, _)| {
                **id == request.session && visible.contains(session)
            })
        else {
            continue;
        };
        let Some(source) = ConversationSource::new(kind, provider, created.0) else {
            continue;
        };
        let Some(known) = versions.file(session) else {
            continue;
        };
        let Some(read) = versions.capture(session, false) else {
            continue;
        };
        if window.generation != request.generation || window.loading || !window.has_older {
            continue;
        }
        let (Some(before), Some(request_id)) = (window.before, window.request_id.checked_add(1))
        else {
            continue;
        };
        (window.request_id, window.loading) = (request_id, true);
        let page = vmux_contract::session::history::Page {
            generation: request.generation,
            request_id,
            before,
        };
        let path = file.0.clone();
        let operation = commands.spawn_empty().id();
        if BlockingTaskAttempt::try_from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            operation,
            Lane::Long,
            move |_| {
                ConversationReadOutcome(Some(super::conversation::ReadResult::try_from(
                    ConversationBeforeJob {
                        source,
                        path,
                        boundary: page.before,
                        known,
                    },
                )))
            },
        ))
        .is_err()
        {
            commands.entity(operation).despawn();
            if (window.generation, window.request_id) == (page.generation, page.request_id) {
                window.loading = false;
            }
            continue;
        }
        commands.entity(operation).insert((
            ChildOf(session),
            read,
            page,
            ConversationLoadRevision(0),
        ));
        commands.entity(session).insert((
            EntityTarget::<HistoryRead>::new(operation),
            ConversationLoadPending,
        ));
    }
}
