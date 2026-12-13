use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::PageMetadata;
use vmux_session::{AgentTurnMeta, Route, RunState, Session, SessionId, Transcripts};

use super::super::group::ChatMessages;
use super::HistorySet;
use crate::event::{ChatHistoryMoreRequest, ChatViewport, ChatViewportChanged};
use crate::host::{
    ChatAttachmentHydrationRequest, ChatAttachmentProjection, ChatHistoryQuery, ChatHistoryResult,
    ChatSnapshotProjection, ChatTranscriptProjection, HandoffMessages, SessionView, TranscriptPage,
};

pub(super) struct HistoryPlugin;

impl Plugin for HistoryPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(request_more)
            .add_observer(remember_viewport)
            .add_systems(
                Update,
                (
                    resolve_queries,
                    bevy_ecs::schedule::ApplyDeferred,
                    apply_results,
                    sync,
                )
                    .chain()
                    .in_set(HistorySet),
            );
    }
}

fn remember_viewport(
    event: On<vmux_ecs::UiEvent<ChatViewportChanged>>,
    views: Query<&PageMetadata, With<SessionView>>,
    sessions: Query<(Entity, &SessionId, Option<&ChatViewport>), With<Session>>,
    mut commands: Commands,
) {
    let Ok(metadata) = views.get(event.page) else {
        return;
    };
    let Some(Route::Session(id)) = Route::parse(&metadata.url) else {
        return;
    };
    if id.0 != event.payload.session {
        return;
    }
    let Some((entity, _, current)) = sessions.iter().find(|(_, candidate, _)| **candidate == id)
    else {
        return;
    };
    let mut position = event.payload.viewport;
    position.top = position.top.max(0);
    if current == Some(&position) {
        return;
    }
    commands.entity(entity).insert(position);
}

fn request_more(
    trigger: On<vmux_ecs::UiEvent<ChatHistoryMoreRequest>>,
    targets: super::super::session::SessionViews,
    mut views: Query<&mut ChatTranscriptProjection, With<SessionView>>,
    sources: Query<(&SessionId, &vmux_session::ConversationHistory)>,
    mut history_requests: MessageWriter<vmux_session::ConversationHistoryMoreRequest>,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    let Some(session) = targets.session(webview) else {
        return;
    };
    let Ok(mut transcript) = views.get_mut(webview) else {
        return;
    };
    if transcript.state.loaded_start == 0 {
        if let Ok((id, history)) = sources.get(session)
            && history.has_older
            && !history.loading
            && !transcript.state.loading
        {
            history_requests.write(vmux_session::ConversationHistoryMoreRequest {
                session: id.clone(),
                generation: history.generation,
            });
        }
        return;
    }
    let Some(query) = crate::host::session::ChatTranscriptProjectionMut(&mut transcript)
        .start_history_query(webview, session)
    else {
        return;
    };
    commands.spawn(query);
    commands.trigger(
        vmux_ecs::UiStateWrite::<crate::state::ChatUiState>::from_event(webview, &transcript.state),
    );
}

fn sync(
    targets: super::super::session::SessionViews,
    sources: Query<(&SessionId, &vmux_session::ConversationHistory)>,
    mut views: Query<
        (Entity, &mut ChatTranscriptProjection),
        (With<SessionView>, With<vmux_ecs::page::PageReady>),
    >,
    mut commands: Commands,
) {
    for (view, mut transcript) in &mut views {
        let Some(session) = targets.session(view) else {
            continue;
        };
        let Ok((id, history)) = sources.get(session) else {
            continue;
        };
        let loading = if transcript.state.loaded_start == 0 {
            history.loading
        } else {
            transcript.state.loading
        };
        let has_older = transcript.state.loaded_start > 0 || history.has_older;
        if transcript.state.has_older == has_older && transcript.state.loading == loading {
            continue;
        }
        transcript.state.has_older = has_older;
        transcript.state.loading = loading;
        commands.trigger(
            vmux_ecs::UiStateWrite::<crate::state::ChatUiState>::from_event(
                view,
                &crate::state::ChatUiStatePatch {
                    history_status: Some(crate::event::ChatHistoryStatus {
                        session: id.0.clone(),
                        has_older,
                        loading,
                    }),
                    ..Default::default()
                },
            ),
        );
    }
}

fn resolve_queries(
    queries: Query<(Entity, &ChatHistoryQuery)>,
    sessions: Query<(&RunState, Option<&AgentTurnMeta>)>,
    transcripts: Transcripts,
    handoffs: HandoffMessages,
    mut commands: Commands,
) {
    for (entity, query) in &queries {
        let page = sessions.get(query.session).ok().map(|(state, turn_meta)| {
            let imported_messages = handoffs.messages(query.session);
            let durations = turn_meta
                .map(|meta| meta.durations.as_slice())
                .unwrap_or(&[]);
            let page = transcripts.read(query.session, |transcript| {
                ChatMessages::new(
                    &imported_messages,
                    &transcript.messages,
                    &transcript.created_at,
                    durations,
                    matches!(state, RunState::Streaming),
                )
                .with_event_ids(&transcript.event_ids)
                .before(query.before as usize, query.limit as usize)
            });
            TranscriptPage {
                items: page.items,
                start: u32::try_from(page.start).unwrap_or(u32::MAX),
                end: u32::try_from(page.end).unwrap_or(u32::MAX),
                total: u32::try_from(page.total).unwrap_or(u32::MAX),
            }
        });
        commands
            .entity(entity)
            .remove::<ChatHistoryQuery>()
            .insert(ChatHistoryResult {
                webview: query.webview,
                generation: query.generation,
                request_id: query.request_id,
                page,
            });
    }
}

fn apply_results(
    results: Query<(Entity, &ChatHistoryResult)>,
    mut views: Query<
        (
            &mut ChatTranscriptProjection,
            &ChatSnapshotProjection,
            &ChatAttachmentProjection,
        ),
        With<SessionView>,
    >,
    mut commands: Commands,
) {
    for (entity, result) in &results {
        let Ok((mut transcript, snapshot, attachments)) = views.get_mut(result.webview) else {
            commands.entity(entity).despawn();
            continue;
        };
        let mut changed = crate::host::session::ChatTranscriptProjectionMut(&mut transcript)
            .finish_history_query(result);
        changed |= crate::host::media::hydration::ChatAttachmentProjectionOps(attachments)
            .hydrate_transcript(&mut transcript.state);
        commands.entity(entity).despawn();
        if changed {
            commands.trigger(
                vmux_ecs::UiStateWrite::<crate::state::ChatUiState>::from_event(
                    result.webview,
                    &transcript.state,
                ),
            );
        }
        let paths = crate::host::media::hydration::ChatAttachmentProjectionOps(attachments)
            .hydration_paths(&transcript.state, &snapshot.0);
        if !paths.is_empty() {
            commands.trigger(ChatAttachmentHydrationRequest {
                webview: result.webview,
                paths,
            });
        }
    }
}
