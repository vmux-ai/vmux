use std::cmp::Reverse;
use std::mem;
use std::path::Path;
#[cfg(test)]
use vmux_api::session::MemberKind;
use vmux_api::session::SessionRouteUrl;

use bevy_app::{App, Plugin as BevyPlugin};
use bevy_ecs::prelude::*;
use vmux_api::chat::{
    PromptHistory, PromptHistoryRequest, ResumableSessionEntry, ResumableSessions,
    ResumeListRequest, ResumeSession,
};
use vmux_api::command_bar::CommandBarUiState;
use vmux_api::session::Message as SessionMessage;
use vmux_contract::team::Profile;
#[cfg(test)]
use vmux_ecs::EntityTarget;
use vmux_ecs::time::{CivilDate, CivilDateTime, EpochMillis, Local};
use vmux_ecs::{Cwd, Description, LastActivatedAt, PageOpenRequest, PageOpenTarget, UiStateWrite};
use vmux_git::{RepoInfoCache, RepoInfoCached};
use vmux_session::{
    AgentFamily, AgentId, ProviderSessionTombstones, Route, Session, SessionDuplicate, SessionId,
    Transcripts,
};
#[cfg(test)]
use vmux_session::{ProviderKind, ProviderSessionId};
use vmux_ui::i18n::translate;

use crate::event::ChatResumeQueryRequest;
use crate::host::session::{ChatResumeProjection, SessionView};
use crate::state::ChatUiState;

pub(super) struct ResumePlugin;

impl BevyPlugin for ResumePlugin {
    fn build(&self, app: &mut App) {
        app.register_required_components::<SessionView, ChatResumeProjection>()
            .add_plugins(vmux_ecs::UiIpcEventPlugin::<(
                PromptHistoryRequest,
                ResumeListRequest,
                ResumeSession,
                ChatResumeQueryRequest,
            )>::default())
            .add_observer(prompt_history)
            .add_observer(list)
            .add_observer(open)
            .add_observer(query)
            .add_observer(collect_native)
            .add_observer(collect_provider)
            .add_observer(apply_stages);
    }
}

#[derive(EntityEvent)]
struct BuildResumePage {
    #[event_target]
    webview: Entity,
    request_id: u64,
    query: String,
    offset: u32,
    for_chat: bool,
}

#[derive(EntityEvent)]
struct FinishResumePage {
    #[event_target]
    webview: Entity,
    request_id: u64,
    query: String,
    offset: u32,
    now: i64,
    for_chat: bool,
    sessions: Vec<(i64, ResumableSessionEntry)>,
}

#[derive(EntityEvent)]
struct CollectProviderResumePage {
    #[event_target]
    webview: Entity,
    request_id: u64,
    query: String,
    offset: u32,
    now: i64,
    for_chat: bool,
    sessions: Vec<(i64, ResumableSessionEntry)>,
}

fn collect_native(
    trigger: On<BuildResumePage>,
    sessions: Query<
        (
            &SessionId,
            &Name,
            &Description,
            &Cwd,
            &LastActivatedAt,
            Option<&AgentId>,
            Option<&Profile>,
        ),
        (With<Session>, Without<SessionDuplicate>),
    >,
    mut cache: Option<Single<&mut RepoInfoCache>>,
    mut commands: Commands,
) {
    let query_lower = trigger.query.trim().to_ascii_lowercase();
    let now = vmux_ecs::UnixMillis::now().0;
    let mut rows = Vec::new();
    for (id, name, description, cwd, activated, agent, profile) in &sessions {
        let info = cache
            .as_mut()
            .and_then(|c| RepoInfoCached::from((&mut c.store, cwd.0.as_path())).0);
        let subtitle = cwd
            .0
            .file_name()
            .unwrap_or(cwd.0.as_os_str())
            .to_string_lossy()
            .into_owned();
        let project = info
            .as_ref()
            .map(String::from)
            .filter(|p| !p.is_empty())
            .unwrap_or_else(|| subtitle.clone());
        let branch = info.map_or_else(String::new, |i| i.branch);
        let agent_name = agent
            .map(|a| {
                let family = AgentFamily::from(a.0.as_str());
                let fallback = profile.map_or(a.0.as_str(), |p| p.name.as_str());
                Option::<&str>::from(&family)
                    .map(str::to_string)
                    .unwrap_or_else(|| {
                        if !fallback.trim().is_empty() {
                            fallback.to_string()
                        } else {
                            family.as_ref().to_string()
                        }
                    })
            })
            .filter(|agent| !agent.is_empty())
            .unwrap_or_else(|| translate("sessions-title"));
        let cwd_str = cwd.0.to_string_lossy().into_owned();
        if !query_lower.is_empty()
            && ![
                name.as_str(),
                description.0.as_str(),
                cwd_str.as_str(),
                project.as_str(),
                branch.as_str(),
                agent_name.as_str(),
            ]
            .iter()
            .any(|value| value.to_ascii_lowercase().contains(&query_lower))
        {
            continue;
        }
        let age_seconds = now.saturating_sub(activated.0.max(0)).max(0) as u64 / 1_000;
        let updated_at = CivilDateTime::try_from(Local(EpochMillis(activated.0)))
            .map(|t| CivilDate::from(t).to_string())
            .unwrap_or_default();
        rows.push((
            activated.0,
            ResumableSessionEntry {
                kind: "session".to_string(),
                sid: id.0.clone(),
                cwd: cwd_str,
                url: String::from(SessionRouteUrl(&Route::Session(id.clone()), "vmux")),
                title: name.as_str().to_string(),
                latest: description.0.clone(),
                subtitle,
                age_seconds,
                updated_at,
                agent_name,
                project,
                branch,
                ..Default::default()
            },
        ));
    }
    commands.trigger(CollectProviderResumePage {
        webview: trigger.webview,
        request_id: trigger.request_id,
        query: trigger.query.clone(),
        offset: trigger.offset,
        now,
        for_chat: trigger.for_chat,
        sessions: rows,
    });
}

fn collect_provider(
    mut trigger: On<CollectProviderResumePage>,
    linked: Query<
        (&crate::ProviderKind, &crate::ProviderSessionId),
        (With<Session>, Without<SessionDuplicate>),
    >,
    providers: crate::provider::Entries,
    tombstones: ProviderSessionTombstones,
    mut commands: Commands,
) {
    let event = trigger.event_mut();
    let query_lower = event.query.trim().to_ascii_lowercase();
    let mut rows = mem::take(&mut event.sessions);
    for entity in providers.selected() {
        let Some(session) = providers.record(entity) else {
            continue;
        };
        let family = AgentFamily::from(session.agent.0.as_str());
        if linked.iter().any(|(kind, sid)| {
            sid == session.id
                && AgentFamily::from(kind.0.strip_prefix("acp:").unwrap_or(&kind.0)) == family
        }) || tombstones.contains_family(&family, &session.id.0)
        {
            continue;
        }
        let cwd = &session.cwd.0;
        let subtitle = cwd
            .file_name()
            .unwrap_or(cwd.as_os_str())
            .to_string_lossy()
            .into_owned();
        if !query_lower.is_empty()
            && ![
                session.name.as_str(),
                session.description.0.as_str(),
                cwd.to_str().unwrap_or_default(),
                subtitle.as_str(),
                session.agent.0.as_str(),
                session.agent_name.map_or("", Name::as_str),
            ]
            .iter()
            .any(|value| value.to_ascii_lowercase().contains(&query_lower))
        {
            continue;
        }
        let age_seconds =
            event.now.saturating_sub(session.updated_at.0.max(0)).max(0) as u64 / 1_000;
        let updated_at = CivilDateTime::try_from(Local(EpochMillis(session.updated_at.0)))
            .map(|t| CivilDate::from(t).to_string())
            .unwrap_or_default();
        rows.push((
            session.updated_at.0,
            ResumableSessionEntry {
                kind: session.kind.0.clone(),
                sid: session.id.0.clone(),
                cwd: cwd.to_string_lossy().into_owned(),
                title: session.name.as_str().to_string(),
                latest: session.description.0.clone(),
                project: subtitle.clone(),
                subtitle,
                age_seconds,
                updated_at,
                agent_name: {
                    let fallback = session.agent_name.map_or("", Name::as_str);
                    Option::<&str>::from(&family)
                        .map(str::to_string)
                        .unwrap_or_else(|| {
                            if !fallback.trim().is_empty() {
                                fallback.to_string()
                            } else {
                                family.as_ref().to_string()
                            }
                        })
                },
                cross_runtime: true,
                ..Default::default()
            },
        ));
    }
    commands.trigger(FinishResumePage {
        webview: event.webview,
        request_id: event.request_id,
        query: event.query.clone(),
        offset: event.offset,
        now: event.now,
        for_chat: event.for_chat,
        sessions: rows,
    });
}

fn apply_stages(
    mut trigger: On<FinishResumePage>,
    states: Query<
        (&SessionId, &crate::Stage, Option<&crate::RunState>),
        (With<Session>, Without<SessionDuplicate>),
    >,
    providers: crate::provider::Entries,
    stages: Query<
        (
            &crate::StageId,
            &Name,
            &vmux_ecs::Order,
            Has<vmux_contract::Terminal>,
        ),
        With<crate::StageDefinition>,
    >,
    provider_stages: Query<
        (
            &crate::ProviderKind,
            &crate::ProviderSessionId,
            &crate::Stage,
            &crate::StageChangedAt,
            &crate::SourceUpdatedAt,
        ),
        With<crate::ProviderStage>,
    >,
    mut projections: Query<&mut ChatResumeProjection, With<SessionView>>,
    mut commands: Commands,
) {
    let event = trigger.event_mut();
    let default_stage = stages
        .iter()
        .filter(|(_, _, _, terminal)| !terminal)
        .min_by_key(|(_, _, order, _)| order.0)
        .map(|(id, _, _, _)| id.0.as_str())
        .unwrap_or("in_progress");
    for (updated_at, entry) in &mut event.sessions {
        let (mut stage, mut runtime) = (default_stage, "inactive");
        if entry.kind == "session" {
            if let Some((_, current, state)) = states.iter().find(|(id, _, _)| id.0 == entry.sid) {
                stage = &current.0.0;
                runtime = state.map_or("inactive", AsRef::as_ref);
            }
        } else if let Some(provider) = providers.get(&entry.kind, &entry.sid) {
            for (kind, id, current, changed, source) in &provider_stages {
                let effective = if source.0 == 0 { changed.0 } else { source.0 };
                if kind == provider.kind
                    && id == provider.id
                    && effective >= crate::SourceUpdatedAt::from(&provider).0
                {
                    stage = &current.0.0;
                    break;
                }
            }
        }
        (entry.stage, entry.runtime) = (stage.to_string(), runtime.to_string());
        if let Some((_, name, order, terminal)) = stages.iter().find(|(id, _, _, _)| id.0 == stage)
        {
            entry.stage_name = name.as_str().to_string();
            entry.stage_order = order.0;
            entry.terminal = terminal;
        }
        entry.stale = !entry.terminal
            && !matches!(runtime, "streaming" | "awaiting" | "installing" | "errored")
            && event.now.saturating_sub(*updated_at).max(0) as u64
                >= crate::SessionSummaryProjection::STALE_AFTER * 1_000;
    }
    event
        .sessions
        .sort_by_key(|(activated, _)| Reverse(*activated));
    let total = event.sessions.len() as u32;
    let page_sessions: Vec<_> = event
        .sessions
        .iter()
        .skip(event.offset as usize)
        .take(ResumableSessions::PAGE as usize)
        .map(|(_, session)| session.clone())
        .collect();
    if event.for_chat {
        if let Ok(mut projection) = projections.get_mut(event.webview)
            && projection.0.request_id == event.request_id
            && projection.0.query == event.query
            && projection.0.active
        {
            projection.0.sessions = page_sessions;
            projection.0.rows = Vec::from(super::command_bar::ResumeRows {
                sessions: &projection.0.sessions,
                filter: "",
            });
            projection.0.total = total;
            projection.0.loading = false;
            commands.trigger(UiStateWrite::<ChatUiState>::from_event(
                event.webview,
                &projection.0,
            ));
        }
    } else {
        let response = ResumableSessions {
            request_id: event.request_id,
            query: event.query.clone(),
            sessions: page_sessions,
            offset: event.offset,
            total,
        };
        commands.trigger(UiStateWrite::<CommandBarUiState>::from_event(
            event.webview,
            &response,
        ));
    }
}

fn prompt_history(
    trigger: On<vmux_ecs::UiEvent<PromptHistoryRequest>>,
    sessions: Query<
        (Entity, &Cwd, &AgentId, &LastActivatedAt),
        (With<Session>, Without<SessionDuplicate>),
    >,
    transcripts: Transcripts,
    mut commands: Commands,
) {
    let request = &trigger.event().payload;
    let requested_cwd = Path::new(&request.cwd);
    let mut matching = sessions
        .iter()
        .filter(|(_, cwd, agent, _)| agent.0 == request.agent && cwd.0.as_path() == requested_cwd)
        .map(|(entity, _, _, activated)| (activated.0, entity))
        .collect::<Vec<_>>();
    matching.sort_by_key(|(activated, _)| *activated);
    let mut prompts = Vec::new();
    for (_, session) in matching {
        for message in transcripts.get(session).messages {
            let SessionMessage::User { text, .. } = message else {
                continue;
            };
            if !text.trim().is_empty() {
                prompts.push(text);
            }
        }
    }
    if prompts.len() > 100 {
        prompts.drain(..prompts.len() - 100);
    }
    commands.trigger(UiStateWrite::<CommandBarUiState>::from_event(
        trigger.event().page,
        &PromptHistory { prompts },
    ));
}

fn list(trigger: On<vmux_ecs::UiEvent<ResumeListRequest>>, mut commands: Commands) {
    let request = &trigger.event().payload;
    commands.trigger(BuildResumePage {
        webview: trigger.event().page,
        request_id: request.request_id,
        query: request.query.clone(),
        offset: request.offset,
        for_chat: false,
    });
}

fn open(
    trigger: On<vmux_ecs::UiEvent<ResumeSession>>,
    parents: Query<&ChildOf>,
    sessions: Query<&SessionId, With<Session>>,
    mut opens: MessageWriter<PageOpenRequest>,
) {
    let request = &trigger.event().payload;
    if request.kind != "session" || !sessions.iter().any(|session| session.0 == request.sid) {
        return;
    }
    let Ok(parent) = parents.get(trigger.event().page) else {
        return;
    };
    opens.write(PageOpenRequest {
        target: PageOpenTarget::Stack(parent.parent()),
        url: String::from(SessionRouteUrl(
            &Route::Session(SessionId(request.sid.clone())),
            "vmux",
        )),
        request_id: None,
    });
}

fn query(
    trigger: On<vmux_ecs::UiEvent<ChatResumeQueryRequest>>,
    mut projections: Query<&mut ChatResumeProjection, With<SessionView>>,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    let request = &trigger.event().payload;
    let Ok(mut projection) = projections.get_mut(webview) else {
        return;
    };
    if projection.0.active == request.active && projection.0.query == request.query {
        return;
    }
    projection.0.request_id = projection.0.request_id.wrapping_add(1).max(1);
    projection.0.active = request.active;
    projection.0.query.clone_from(&request.query);
    projection.0.sessions.clear();
    projection.0.rows.clear();
    projection.0.total = 0;
    projection.0.loading = request.active;
    if request.active {
        commands.trigger(BuildResumePage {
            webview,
            request_id: projection.0.request_id,
            query: request.query.clone(),
            offset: 0,
            for_chat: true,
        });
    } else {
        commands.trigger(UiStateWrite::<ChatUiState>::from_event(
            webview,
            &projection.0,
        ));
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;
    use crate::event::ChatResumeState;
    use vmux_api::command_bar::CommandBarUiStatePatch;
    use vmux_api::session::{EventId, MemberId};
    use vmux_ecs::time::TimePlugin;

    #[derive(Resource, Default)]
    struct Responses {
        resumes: Vec<ResumableSessions>,
        prompt_histories: Vec<PromptHistory>,
        chat_resumes: Vec<ChatResumeState>,
    }

    impl Responses {
        fn command_bar(
            trigger: On<UiStateWrite<CommandBarUiState>>,
            mut responses: ResMut<Responses>,
        ) {
            if let Some(resume) = <CommandBarUiStatePatch as vmux_api::UiStatePatch<
                ResumableSessions,
            >>::payload(&trigger.event().update)
            {
                responses.resumes.push(resume.clone());
            }
            if let Some(history) = <CommandBarUiStatePatch as vmux_api::UiStatePatch<
                PromptHistory,
            >>::payload(&trigger.event().update)
            {
                responses.prompt_histories.push(history.clone());
            }
        }

        fn chat(trigger: On<UiStateWrite<ChatUiState>>, mut responses: ResMut<Responses>) {
            if let Some(resume) = <crate::state::ChatUiStatePatch as vmux_api::UiStatePatch<
                ChatResumeState,
            >>::payload(&trigger.event().update)
            {
                responses.chat_resumes.push(resume.clone());
            }
        }
    }

    fn spawn_session(world: &mut World) -> Entity {
        world
            .spawn((
                Session,
                SessionId("session-1".into()),
                Name::new("Repair resume"),
                Description("Restore delegated session requests".into()),
                Cwd("/work/vmux".into()),
                LastActivatedAt(2),
                AgentId("codex".into()),
            ))
            .id()
    }

    #[test]
    fn delegated_start_requests_answer_from_the_local_session_catalog() {
        let mut app = App::new();
        app.init_resource::<Responses>()
            .add_message::<PageOpenRequest>()
            .add_plugins(ResumePlugin)
            .add_observer(Responses::command_bar);
        let stack = app.world_mut().spawn_empty().id();
        let webview = app.world_mut().spawn(ChildOf(stack)).id();
        let session_id = SessionId("session-1".into());
        let session = spawn_session(app.world_mut());
        app.world_mut().spawn((
            vmux_session::ConversationEvent,
            vmux_session::EventIdentity {
                event_id: EventId::new("event-1"),
                actor_id: MemberId::from((&session_id, MemberKind::Human)),
                client_op_id: None,
                sequence: 1,
                reply_to: None,
            },
            vmux_session::MessageContent(SessionMessage::from("First prompt")),
            vmux_ecs::CreatedAt(3),
            ChildOf(session),
        ));

        app.world_mut().trigger(vmux_ecs::UiEvent {
            page: webview,
            payload: ResumeListRequest {
                request_id: 9,
                query: "vmux".into(),
                offset: 0,
            },
        });
        app.world_mut().trigger(vmux_ecs::UiEvent {
            page: webview,
            payload: PromptHistoryRequest {
                agent: "codex".into(),
                cwd: "/work/vmux".into(),
            },
        });
        app.world_mut().trigger(vmux_ecs::UiEvent {
            page: webview,
            payload: ResumeSession {
                kind: "session".into(),
                sid: "session-1".into(),
                cwd: "/work/vmux".into(),
                open: None,
            },
        });
        app.world_mut().flush();

        let responses = app.world().resource::<Responses>();
        assert_eq!(responses.resumes.len(), 1);
        assert_eq!(responses.resumes[0].request_id, 9);
        assert_eq!(responses.resumes[0].total, 1);
        assert_eq!(responses.resumes[0].sessions[0].kind, "session");
        assert_eq!(responses.resumes[0].sessions[0].sid, "session-1");
        assert_eq!(responses.prompt_histories.len(), 1);
        assert_eq!(responses.prompt_histories[0].prompts, ["First prompt"]);
        let opened = app
            .world_mut()
            .resource_mut::<Messages<PageOpenRequest>>()
            .drain()
            .collect::<Vec<_>>();
        assert_eq!(opened.len(), 1);
        assert_eq!(opened[0].url, "vmux://sessions/session-1");
        assert!(matches!(
            opened[0].target,
            PageOpenTarget::Stack(entity) if entity == stack
        ));
    }

    #[test]
    fn dismissed_provider_sessions_stay_out_of_resume_results() {
        let mut app = App::new();
        app.init_resource::<Responses>()
            .add_plugins((
                TimePlugin,
                vmux_ecs::OperationPlugin,
                crate::DomainPlugin,
                ResumePlugin,
            ))
            .add_observer(Responses::command_bar);
        let source = app
            .world_mut()
            .spawn((
                crate::provider::Source,
                crate::provider::Origin::Native,
                AgentId("codex".into()),
                crate::provider::Capability::Pending,
                crate::provider::Generation(1),
            ))
            .id();
        let operation = app
            .world_mut()
            .spawn((
                crate::provider::Read {
                    generation: 1,
                    wire_id: 0,
                },
                ChildOf(source),
                vmux_ecs::OperationBundle::try_new("provider catalog")
                    .unwrap()
                    .running(),
            ))
            .id();
        app.world_mut()
            .entity_mut(source)
            .insert(EntityTarget::<crate::provider::Read>::new(operation));
        app.world_mut().write_message(crate::provider::Received {
            operation,
            supported: true,
            result: Ok(vec![vmux_session::ProviderSession {
                kind: "acp:codex".into(),
                sid: "provider-session".into(),
                agent: "codex".into(),
                name: "Removed session".into(),
                cwd: "/work/vmux".into(),
                updated_at: 2,
                ..Default::default()
            }]),
        });
        app.world_mut().spawn((
            crate::ProviderSessionTombstone,
            ProviderKind("acp:codex".into()),
            ProviderSessionId("provider-session".into()),
        ));
        app.update();
        let webview = app.world_mut().spawn_empty().id();

        app.world_mut().trigger(vmux_ecs::UiEvent {
            page: webview,
            payload: ResumeListRequest {
                request_id: 11,
                query: String::new(),
                offset: 0,
            },
        });
        app.world_mut().flush();

        let responses = app.world().resource::<Responses>();
        assert_eq!(responses.resumes.len(), 1);
        assert_eq!(responses.resumes[0].total, 0);
        assert!(responses.resumes[0].sessions.is_empty());
    }

    #[test]
    fn chat_resume_query_uses_the_same_local_session_catalog() {
        let mut app = App::new();
        app.init_resource::<Responses>()
            .add_plugins(ResumePlugin)
            .add_observer(Responses::chat);
        spawn_session(app.world_mut());
        let webview = app.world_mut().spawn(SessionView).id();

        app.world_mut().trigger(vmux_ecs::UiEvent {
            page: webview,
            payload: ChatResumeQueryRequest {
                active: true,
                query: "repair".into(),
            },
        });
        app.world_mut().flush();

        let responses = app.world().resource::<Responses>();
        assert_eq!(responses.chat_resumes.len(), 1);
        assert!(responses.chat_resumes[0].active);
        assert!(!responses.chat_resumes[0].loading);
        assert_eq!(responses.chat_resumes[0].sessions.len(), 1);
        assert_eq!(responses.chat_resumes[0].sessions[0].sid, "session-1");
    }

    #[test]
    fn forward_cursor_pagination_walks_over_one_thousand_sessions_without_duplicates() {
        let mut app = App::new();
        app.init_resource::<Responses>()
            .add_plugins(ResumePlugin)
            .add_observer(Responses::command_bar);
        let total_sessions: u32 = 1_050;
        for index in 0..total_sessions {
            app.world_mut().spawn((
                Session,
                SessionId(format!("session-{index:04}")),
                Name::new(format!("History Session #{index}")),
                Description(format!("Summary {index}")),
                Cwd("/work/vmux".into()),
                LastActivatedAt(1_700_000_000_000 + i64::from(index) * 1_000),
                AgentId("codex".into()),
            ));
        }
        let webview = app.world_mut().spawn_empty().id();
        let mut seen = HashSet::new();
        let mut offset = 0u32;
        let mut request_id = 1u64;
        loop {
            app.world_mut().trigger(vmux_ecs::UiEvent {
                page: webview,
                payload: ResumeListRequest {
                    request_id,
                    query: String::new(),
                    offset,
                },
            });
            app.world_mut().flush();
            let page = app.world().resource::<Responses>().resumes.last().unwrap();
            assert_eq!(page.total, total_sessions);
            assert_eq!(page.offset, offset);
            assert!(page.sessions.len() <= ResumableSessions::PAGE as usize);
            for entry in &page.sessions {
                assert!(
                    seen.insert(entry.sid.clone()),
                    "duplicate session across cursor pages: {}",
                    entry.sid
                );
            }
            if page.sessions.is_empty() || offset + (page.sessions.len() as u32) >= page.total {
                break;
            }
            offset += page.sessions.len() as u32;
            request_id += 1;
        }
        assert_eq!(seen.len(), total_sessions as usize);
    }
}
