use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::ApplyDeferred;
use vmux_api::address::{AddressIntent, AddressOption, PageAddress, PageAddressPublish};
use vmux_api::session::{AgentSetupRoute, SessionRouteUrl, SetupReadinessUiState};
use vmux_api::{BuiltinIcon, VmuxRoute};
pub use vmux_contract::session::surface::{SetupTarget, SetupView};
use vmux_ecs::page::{HostsPage, PrewarmedPage};
use vmux_ecs::{
    EntityTarget, PageMetadata, PageOpenRequest, PageOpenTarget, ProcessAnchor, UiEvent,
    UiStateWrite, UiStateWriter,
};
use vmux_ui::i18n::{TranslationValue, translate, translate_with};

use super::OnboardingPhase;
use super::draft::{Catalog, Draft};
use crate::event::{ChatComposerDraft, ChatSnapshot, ChatTranscriptState};
use crate::host::{ChatSynced, SessionView};
use crate::onboarding::OnboardingUiState;
use crate::state::{ChatUiState, ChatUiStatePatch};
use crate::{AgentId, Route, RunState, Session, SessionId, SetupPending};

#[vmux_ecs::system_set]
enum ViewsStage {
    Route,
    Targets,
    Titles,
}

pub(super) struct ViewsPlugin;

impl Plugin for ViewsPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (ViewsStage::Route, ViewsStage::Targets, ViewsStage::Titles)
                .chain()
                .after(vmux_ecs::PageOpenSet::HandleKnownPages),
        )
        .add_systems(
            Update,
            (
                (select_route, mark_setup, ApplyDeferred)
                    .chain()
                    .in_set(ViewsStage::Route),
                (sync_targets, ApplyDeferred)
                    .chain()
                    .in_set(ViewsStage::Targets),
                sync_titles.in_set(ViewsStage::Titles),
            ),
        )
        .add_systems(
            PostUpdate,
            (publish_readiness, publish)
                .chain()
                .in_set(OnboardingPhase::Publish),
        );
    }
}

#[derive(Component)]
struct RouteSelection(String);

fn select_route(
    views: Populated<
        (Entity, &PageMetadata, Option<&RouteSelection>),
        (With<HostsPage>, Without<PrewarmedPage>),
    >,
    If(state): If<Single<(&mut Draft, &Catalog)>>,
    mut commands: Commands,
) {
    let (mut draft, catalog) = state.into_inner();
    for (view, metadata, applied) in &views {
        let Ok(requested) = AgentSetupRoute::try_from(metadata.url.as_str()) else {
            if applied.is_some() {
                commands.entity(view).remove::<RouteSelection>();
            }
            continue;
        };
        if applied.is_some_and(|applied| applied.0 == metadata.url) {
            continue;
        }
        if !catalog.0.iter().any(|agent| agent.id == requested.0) {
            continue;
        }
        if !draft.setup_started && !draft.starting {
            draft.agent_id = requested.0;
            draft.dirty = true;
        }
        commands
            .entity(view)
            .insert(RouteSelection(metadata.url.clone()));
    }
}

fn mark_setup(
    views: Populated<(Entity, &PageMetadata, Has<SetupView>), With<HostsPage>>,
    mut commands: Commands,
) {
    for (view, metadata, setup) in &views {
        if Route::try_from(metadata.url.as_str()).ok() == Some(Route::Setup) {
            if !setup {
                commands.entity(view).insert(SetupView);
            }
        } else if setup {
            commands.entity(view).remove::<SetupView>();
        }
    }
}

fn sync_targets(
    mut views: Populated<
        (Entity, &mut PageMetadata, &ChildOf, Has<SessionView>),
        (With<HostsPage>, With<SetupView>, Without<PrewarmedPage>),
    >,
    drafts: Query<&Draft>,
    sessions: Query<
        (
            Entity,
            &SessionId,
            Option<&AgentId>,
            Has<SetupPending>,
            Option<&RunState>,
            Has<ProcessAnchor>,
        ),
        With<Session>,
    >,
    targets: Query<(&EntityTarget<Session>, Has<SetupTarget>)>,
    mut commands: Commands,
) {
    let setup_url = String::from(SessionRouteUrl(&Route::Setup, "vmux"));
    let draft = drafts.single().ok();
    let desired = draft
        .filter(|d| d.setup_started && !d.session_id.is_empty())
        .and_then(|d| {
            sessions
                .iter()
                .find(|(_, id, a, ..)| id.0 == d.session_id && a.is_some_and(|a| a.0 == d.agent_id))
        });
    for (view, mut metadata, parent, session_view) in &mut views {
        let stack = parent.parent();
        let bound_target = targets
            .get(stack)
            .ok()
            .filter(|(_, s)| *s)
            .map(|(t, _)| Entity::from(*t));
        let desired = desired.filter(|(s, ..)| {
            draft.is_some_and(|d| !d.paused) || (session_view && bound_target == Some(*s))
        });
        let Some((session, id, _, pending, state, attached)) = desired else {
            commands
                .entity(stack)
                .remove::<(EntityTarget<Session>, SetupTarget)>();
            if session_view {
                commands.entity(view).remove::<SessionView>();
            }
            continue;
        };
        let bound = bound_target == Some(session);
        let ready = matches!(
            state,
            Some(RunState::Idle | RunState::Streaming | RunState::AwaitingApproval)
        );
        if bound && session_view && !pending && attached && ready {
            metadata.url = String::from(SessionRouteUrl(&Route::Session(id.clone()), "vmux"));
            commands.entity(view).remove::<SetupView>();
            commands.entity(stack).remove::<SetupTarget>();
            let intent = Some(AddressIntent::Navigate {
                url: metadata.url.clone(),
            });
            let current = AddressOption {
                label_key: "sessions-title".to_string(),
                icon: Some(BuiltinIcon::MessagesRound),
                intent,
                ..Default::default()
            };
            let address = PageAddress {
                url: metadata.url.clone(),
                current,
                ..Default::default()
            };
            commands.trigger(UiEvent {
                page: view,
                payload: PageAddressPublish { address },
            });
        } else if !bound {
            commands.entity(view).remove::<(SessionView, ChatSynced)>();
            let snapshot = ChatSnapshot {
                setup_pending: true,
                status: "preparing".into(),
                ..Default::default()
            };
            let patch = ChatUiStatePatch {
                snapshot: Some(Box::new(snapshot)),
                transcript: Some(Box::new(ChatTranscriptState::default())),
                composer_draft: Some(ChatComposerDraft::default()),
                ..Default::default()
            };
            commands.trigger(UiStateWrite::<ChatUiState>::from_event(view, &patch));
            commands
                .entity(stack)
                .insert((EntityTarget::<Session>::new(session), SetupTarget));
            commands.write_message(PageOpenRequest {
                target: PageOpenTarget::Stack(stack),
                url: setup_url.clone(),
                request_id: None,
            });
        }
    }
}

fn sync_titles(
    mut views: Populated<
        (Entity, &mut PageMetadata, Ref<SetupView>),
        (With<HostsPage>, Without<PrewarmedPage>),
    >,
    drafts: Query<(&Draft, &Catalog)>,
    mut commands: Commands,
) {
    let setup_url = String::from(SessionRouteUrl(&Route::Setup, "vmux"));
    let setup_title = drafts
        .single()
        .ok()
        .filter(|(d, _)| d.setup_started)
        .and_then(|(d, cat)| cat.0.iter().find(|a| a.id == d.agent_id))
        .map(|a| {
            translate_with(
                "onboarding-setup-agent",
                &[("agent", TranslationValue::String(&a.name))],
            )
        })
        .unwrap_or_else(|| translate("onboarding-setup"));
    for (view, mut metadata, setup) in &mut views {
        if metadata.title != setup_title {
            metadata.title.clone_from(&setup_title);
        }
        if !setup.is_added() && !metadata.is_changed() {
            continue;
        }
        let current = AddressOption {
            label_key: "onboarding-setup".to_string(),
            icon: Some(BuiltinIcon::MessagesRound),
            intent: Some(AddressIntent::Navigate {
                url: setup_url.clone(),
            }),
            ..Default::default()
        };
        let address = PageAddress {
            url: metadata.url.clone(),
            current,
            ..Default::default()
        };
        commands.trigger(UiEvent {
            page: view,
            payload: PageAddressPublish { address },
        });
    }
}

fn publish_readiness(
    If(draft): If<Single<&Draft>>,
    sessions: Query<(&SessionId, Has<SetupPending>), With<Session>>,
    pages: Populated<(Entity, &PageMetadata), With<HostsPage>>,
    mut writer: UiStateWriter<SetupReadinessUiState>,
) {
    let pending = draft.paused
        || draft.starting
        || draft.failed
        || draft.setup_started
            && (draft.session_id.is_empty()
                || sessions
                    .iter()
                    .any(|(id, pending)| id.0 == draft.session_id && pending));
    let next = SetupReadinessUiState { pending };
    for (view, metadata) in &pages {
        let is_start = VmuxRoute::try_from(metadata.url.as_str())
            .ok()
            .is_some_and(|route| {
                route.as_ref().host_str() == Some("start") && route.as_ref().path() == "/"
            });
        if is_start {
            writer.push_if_changed(view, next.clone());
        }
    }
}

fn publish(
    If(state): If<Single<(&Draft, &Catalog)>>,
    views: Populated<
        (Entity, &ChildOf, Has<SessionView>),
        Or<(With<SetupView>, With<SessionView>)>,
    >,
    targets: Query<(&EntityTarget<Session>, Has<SetupTarget>)>,
    sessions: Query<&SessionId, With<Session>>,
    mut writer: UiStateWriter<OnboardingUiState>,
) {
    let (draft, catalog) = state.into_inner();
    let mut next = OnboardingUiState {
        agents: catalog.0.clone(),
        agent_id: draft.agent_id.clone(),
        starting: draft.starting,
        session_id: draft.session_id.clone(),
        failed: draft.failed,
        paused: draft.paused,
        replies: draft.replies.clone(),
        key_entry_requested: draft.key_entry_requested,
    };
    for (view, parent, session_view) in &views {
        next.starting = draft.starting
            || (!session_view && targets.get(parent.parent()).is_ok_and(|(_, setup)| setup));
        next.session_id = if session_view {
            targets
                .get(parent.parent())
                .ok()
                .and_then(|(target, _)| {
                    let id = sessions.get(Entity::from(*target)).ok()?;
                    (id.0 == draft.session_id).then(|| id.0.clone())
                })
                .unwrap_or_default()
        } else {
            String::new()
        };
        next.key_entry_requested =
            draft.key_entry_requested && (!session_view || !next.session_id.is_empty());
        next.replies = if session_view && next.session_id.is_empty() {
            Vec::new()
        } else {
            draft.replies.clone()
        };
        writer.push_if_changed(view, next.clone());
    }
}
