use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::PageMetadata;
use vmux_session::{AgentTurnMeta, Route, RunState, Session, SessionId, Transcripts};

use super::super::group::ChatMessages;
use super::HistorySet;
use crate::event::{
    CHAT_HISTORY_MAX_PAGE_SIZE, CHAT_HISTORY_PAGE_SIZE, ChatHistoryMoreRequest, ChatViewport,
    ChatViewportChanged,
};
use crate::host::media::hydration::{HydratedTranscript, HydrationPaths};
use crate::host::projection::ChatActivityCounts;
use crate::host::{
    AttachmentHydrationRequest, ChatAttachmentProjection, ChatHistoryOutcome, ChatHistoryQuery,
    ChatSnapshotProjection, ChatTranscriptProjection, HandoffEvent, SessionHandoffMessages,
    SessionView, TranscriptPage,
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
    if transcript.state.loading {
        return;
    }
    transcript.state.request_id = transcript.state.request_id.wrapping_add(1).max(1);
    transcript.state.loading = true;
    commands.spawn(ChatHistoryQuery {
        webview,
        session,
        generation: transcript.state.generation,
        request_id: transcript.state.request_id,
        before: transcript.state.loaded_start,
        limit: CHAT_HISTORY_PAGE_SIZE.min(CHAT_HISTORY_MAX_PAGE_SIZE),
    });
    commands.trigger(
        vmux_ecs::UiStateWrite::<crate::state::ChatUiState>::from_event(webview, &transcript.state),
    );
}

fn sync(
    targets: super::super::session::SessionViews,
    sources: Query<(&SessionId, &vmux_session::ConversationHistory)>,
    mut views: Populated<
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
    queries: Populated<(Entity, &ChatHistoryQuery)>,
    sessions: Query<(&RunState, Option<&AgentTurnMeta>)>,
    transcripts: Transcripts,
    handoffs: Query<(&ChildOf, &vmux_ecs::Order, &crate::MessageContent), With<HandoffEvent>>,
    mut commands: Commands,
) {
    for (entity, query) in &queries {
        let page = sessions.get(query.session).ok().map(|(state, turn_meta)| {
            let imported_messages =
                SessionHandoffMessages::from((query.session, handoffs.iter())).0;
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
            .insert(ChatHistoryOutcome {
                webview: query.webview,
                generation: query.generation,
                request_id: query.request_id,
                page,
            });
    }
}

fn apply_results(
    results: Populated<(Entity, &ChatHistoryOutcome)>,
    mut views: Query<
        (
            &mut ChatTranscriptProjection,
            &ChatSnapshotProjection,
            Option<&ChatAttachmentProjection>,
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
        let mut changed = false;
        if result.generation == transcript.state.generation
            && result.request_id == transcript.state.request_id
            && transcript.state.loading
        {
            transcript.state.loading = false;
            changed = true;
            if let Some(page) = result.page.as_ref()
                && page.end == transcript.state.loaded_start
                && page.start <= page.end
                && page.end <= page.total
            {
                if !page.items.is_empty() {
                    transcript
                        .state
                        .items
                        .splice(0..0, page.items.iter().cloned());
                    transcript.state.prepend_revision =
                        transcript.state.prepend_revision.wrapping_add(1).max(1);
                }
                transcript.state.loaded_start = page.start;
                transcript.state.total = transcript.state.total.max(page.total);
                if page.start > 0 {
                    transcript.state.has_older = true;
                }
                let (subagents, tasks) =
                    <(u32, u32)>::from(ChatActivityCounts(&transcript.state.items));
                transcript.state.active_subagents = subagents;
                transcript.state.active_tasks = tasks;
            }
        }
        if let Some(attachments) = attachments {
            changed |= HydratedTranscript::from((attachments, &mut transcript.state)).0;
        }
        commands.entity(entity).despawn();
        if changed {
            commands.trigger(
                vmux_ecs::UiStateWrite::<crate::state::ChatUiState>::from_event(
                    result.webview,
                    &transcript.state,
                ),
            );
        }
        if let Some(attachments) = attachments {
            let paths = Vec::from(HydrationPaths(attachments, &transcript.state, &snapshot.0));
            if !paths.is_empty() {
                commands.trigger(AttachmentHydrationRequest {
                    webview: result.webview,
                    paths,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::TranscriptPlugin;
    use super::super::ready::MergedTranscriptTail;
    use super::*;
    use crate::event::ChatItem;
    use crate::host::TranscriptTail;
    use bevy_time::TimePlugin;
    use vmux_ecs::{EntityTarget, UiEvent};

    fn history_test_app() -> (App, Entity) {
        let mut app = App::new();
        app.add_plugins((TimePlugin, TranscriptPlugin))
            .add_message::<vmux_session::ConversationHistoryMoreRequest>();
        let session = app.world_mut().spawn((Session, SessionId::from("s"))).id();
        let stack = app
            .world_mut()
            .spawn(EntityTarget::<Session>::new(session))
            .id();
        let webview = app.world_mut().spawn((ChildOf(stack), SessionView)).id();
        (app, webview)
    }

    fn take_history_query(app: &mut App, webview: Entity) -> (u64, u64, u32) {
        app.world_mut().trigger(UiEvent {
            page: webview,
            payload: ChatHistoryMoreRequest,
        });
        app.world_mut().flush();
        let (e, generation, req, before) = app
            .world_mut()
            .query::<(Entity, &ChatHistoryQuery)>()
            .iter(app.world())
            .next()
            .map(|(e, q)| (e, q.generation, q.request_id, q.before))
            .expect("valid history request");
        app.world_mut().despawn(e);
        (generation, req, before)
    }

    fn merge_tail(
        app: &mut App,
        webview: Entity,
        items: Vec<ChatItem>,
        start: u32,
        total: u32,
    ) -> bool {
        let mut t = app
            .world_mut()
            .get_mut::<ChatTranscriptProjection>(webview)
            .unwrap();
        MergedTranscriptTail::from((
            &mut *t,
            TranscriptTail {
                items,
                start,
                total,
            },
        ))
        .0
    }

    #[test]
    fn transcript_history_is_validated_and_merged_by_host_state() {
        let (mut app, webview) = history_test_app();
        assert!(merge_tail(
            &mut app,
            webview,
            vec![ChatItem::user("two"), ChatItem::user("three")],
            2,
            4
        ));
        let (generation, request_id, before) = take_history_query(&mut app, webview);
        assert!(
            app.world()
                .get::<ChatTranscriptProjection>(webview)
                .unwrap()
                .state
                .loading
        );
        app.world_mut().spawn(ChatHistoryOutcome {
            webview,
            generation,
            request_id,
            page: Some(TranscriptPage {
                items: vec![ChatItem::user("zero"), ChatItem::user("one")],
                start: 0,
                end: before,
                total: 4,
            }),
        });
        app.update();
        let state = &app
            .world()
            .get::<ChatTranscriptProjection>(webview)
            .unwrap()
            .state;
        assert_eq!(
            (
                state.loaded_start,
                state.items.len(),
                state.prepend_revision
            ),
            (0, 4, 1)
        );
        assert!(!state.loading);
    }

    #[test]
    fn transcript_rejects_stale_generation_and_cursor_results() {
        let (mut app, webview) = history_test_app();
        merge_tail(
            &mut app,
            webview,
            vec![ChatItem::user("two"), ChatItem::user("three")],
            2,
            4,
        );
        let (stale_gen, stale_req, _) = take_history_query(&mut app, webview);
        merge_tail(&mut app, webview, vec![ChatItem::user("replacement")], 1, 2);
        app.world_mut().spawn(ChatHistoryOutcome {
            webview,
            generation: stale_gen,
            request_id: stale_req,
            page: None,
        });
        app.update();
        let (generation, request_id, before) = take_history_query(&mut app, webview);
        app.world_mut().spawn(ChatHistoryOutcome {
            webview,
            generation,
            request_id,
            page: Some(TranscriptPage {
                items: vec![ChatItem::user("wrong")],
                start: 0,
                end: before.saturating_sub(1),
                total: 4,
            }),
        });
        app.update();
        let state = &app
            .world()
            .get::<ChatTranscriptProjection>(webview)
            .unwrap()
            .state;
        assert_eq!((state.loaded_start, state.items.len()), (1, 1));
        assert!(!state.loading);
    }

    #[test]
    fn multi_page_upward_pagination_prepends_pages_without_duplicates_or_gaps() {
        let (mut app, webview) = history_test_app();
        let total_items: u32 = 2_040;
        let initial_start: u32 = 2_000;
        let tail_items: Vec<ChatItem> = (initial_start..total_items)
            .map(|idx| ChatItem::user(format!("msg-{idx}")))
            .collect();
        assert!(merge_tail(
            &mut app,
            webview,
            tail_items,
            initial_start,
            total_items
        ));
        let mut expected_revision = 0u64;
        for step in 0..5u32 {
            let (generation, request_id, before) = take_history_query(&mut app, webview);
            let page_start = before.saturating_sub(CHAT_HISTORY_PAGE_SIZE);
            let page_items: Vec<ChatItem> = (page_start..before)
                .map(|idx| ChatItem::user(format!("msg-{idx}")))
                .collect();
            app.world_mut().spawn(ChatHistoryOutcome {
                webview,
                generation,
                request_id,
                page: Some(TranscriptPage {
                    items: page_items,
                    start: page_start,
                    end: before,
                    total: total_items,
                }),
            });
            app.update();
            expected_revision += 1;
            let state = &app
                .world()
                .get::<ChatTranscriptProjection>(webview)
                .unwrap()
                .state;
            assert_eq!(
                state.loaded_start,
                initial_start - (step + 1) * CHAT_HISTORY_PAGE_SIZE
            );
            assert_eq!(state.prepend_revision, expected_revision);
            assert!(state.has_older);
            assert!(!state.loading);
        }
        let state = &app
            .world()
            .get::<ChatTranscriptProjection>(webview)
            .unwrap()
            .state;
        assert_eq!(state.loaded_start, 1_800);
        assert_eq!(state.items.len(), 240);
        for (offset, item) in state.items.iter().enumerate() {
            let expected = format!("msg-{}", 1_800 + offset);
            assert_eq!(item, &ChatItem::user(expected));
        }
    }
}
