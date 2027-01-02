use bevy_app::{App, PostUpdate};
use bevy_ecs::prelude::*;
use std::path::Path;
use vmux_api::session::SessionRouteUrl;
use vmux_api::session::SetupReadinessUiState;
use vmux_contract::store::WorkspaceRestore;
use vmux_ecs::page::{HostsPage, PrewarmedPage};
use vmux_ecs::{PageOpenTarget, UiStatePlugin};
use vmux_ecs::{UiEvent, UiIpcEventPlugin};
use vmux_profile::{ProjectsRootFilter, ProjectsRootQuery};

use super::StartRequest;
use crate::onboarding::{
    AuthenticationChosen, ChatKeyEntryChanged, OnboardingChooseAgent, OnboardingConnect,
    OnboardingUiState,
};
pub use draft::ProvidersChanged;
use draft::{Catalog, Draft, DraftPlugin, Entered};
use views::ViewsPlugin;
pub use views::{SetupTarget, SetupView};

mod browser_bridge;
mod draft;
#[cfg(test)]
mod tests;
mod views;

pub(super) struct OnboardingPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum OnboardingPhase {
    Begin,
    Providers,
    Publish,
    Save,
}

impl bevy_app::Plugin for OnboardingPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            UiStatePlugin::<OnboardingUiState>::default(),
            UiStatePlugin::<SetupReadinessUiState>::default(),
            UiStatePlugin::<crate::onboarding::KeyEntryUiState>::default(),
            UiIpcEventPlugin::<(OnboardingConnect, OnboardingChooseAgent)>::default(),
            UiIpcEventPlugin::<(ChatKeyEntryChanged, crate::event::ChatRetrySession)>::default(),
            DraftPlugin,
            ViewsPlugin,
            browser_bridge::BrowserBridgePlugin,
        ))
        .add_message::<ProvidersChanged>()
        .add_message::<StartRequest>()
        .add_message::<vmux_ecs::PageOpenRequest>()
        .configure_sets(
            PostUpdate,
            (
                OnboardingPhase::Begin,
                OnboardingPhase::Providers,
                OnboardingPhase::Publish,
                OnboardingPhase::Save,
            )
                .chain(),
        )
        .add_observer(connect)
        .add_observer(authentication_chosen)
        .add_observer(request_key)
        .add_observer(choose_agent)
        .add_observer(created)
        .add_observer(cancelled)
        .add_observer(resumed)
        .add_systems(PostUpdate, begin.in_set(OnboardingPhase::Begin));
    }
}

fn begin(
    If(draft): If<Single<(Entity, &Draft), Without<Entered>>>,
    sessions: Query<
        (
            Entity,
            &crate::SessionId,
            Option<&crate::AgentId>,
            Option<&crate::RunState>,
            Has<vmux_ecs::ProcessAnchor>,
            Option<&vmux_ecs::LastActivatedAt>,
        ),
        With<crate::Session>,
    >,
    pending: Query<(), With<crate::SetupPending>>,
    restore: Query<&WorkspaceRestore>,
    pages: Query<(&vmux_ecs::PageMetadata, &ChildOf), With<HostsPage>>,
    stacks: Query<
        (&vmux_ecs::PageMetadata, Has<vmux_ecs::Active>),
        With<vmux_contract::PageNavigation>,
    >,
    mut commands: Commands,
) {
    let (owner, draft) = draft.into_inner();
    if restore.iter().any(|restore| !restore.complete) {
        return;
    }
    let mut actual_page = false;
    let mut entry: Option<(Entity, bool)> = None;
    for (metadata, parent) in &pages {
        let Ok((stack, active)) = stacks.get(parent.parent()) else {
            continue;
        };
        actual_page = true;
        if metadata.url != "vmux://start/" || stack.url != "vmux://start/" {
            continue;
        }
        if entry.is_none_or(|(_, selected)| active && !selected) {
            entry = Some((parent.parent(), active));
        }
    }
    if !actual_page {
        return;
    }
    commands.entity(owner).insert(Entered);
    let Some((stack, _)) = entry else {
        return;
    };
    let mut recorded = None;
    let mut ready = None;
    let mut recorded_setup = None;
    for (session, id, agent, state, attached, activated) in &sessions {
        if !draft.paused
            && !draft.session_id.is_empty()
            && draft.session_id == id.0
            && agent.is_some_and(|agent| draft.agent_id.is_empty() || agent.0 == draft.agent_id)
        {
            recorded = Some(id.clone());
            if pending.contains(session)
                || !attached
                || !matches!(
                    state,
                    Some(
                        crate::RunState::Idle
                            | crate::RunState::Streaming
                            | crate::RunState::AwaitingApproval
                    )
                )
            {
                recorded_setup = Some(session);
            }
            break;
        }
        if !attached
            || !matches!(
                state,
                Some(
                    crate::RunState::Idle
                        | crate::RunState::Streaming
                        | crate::RunState::AwaitingApproval
                )
            )
        {
            continue;
        }
        if !draft.agent_id.is_empty() && agent.is_none_or(|agent| agent.0 != draft.agent_id) {
            continue;
        }
        let activated = activated.map(|value| value.0).unwrap_or_default();
        if ready
            .as_ref()
            .is_none_or(|(timestamp, previous): &(i64, crate::SessionId)| {
                activated > *timestamp || activated == *timestamp && id.0 < previous.0
            })
        {
            ready = Some((activated, id.clone()));
        }
    }
    let selected = recorded.or_else(|| ready.map(|(_, id)| id));
    let Some(selected) = selected else {
        return;
    };
    let url = if let Some(session) = recorded_setup {
        commands.entity(stack).insert((
            vmux_ecs::EntityTarget::<crate::Session>::new(session),
            SetupTarget,
        ));
        commands.entity(session).insert(crate::SetupPending);
        String::from(SessionRouteUrl(&crate::Route::Setup, "vmux"))
    } else {
        String::from(SessionRouteUrl(&crate::Route::Session(selected), "vmux"))
    };
    commands.write_message(vmux_ecs::PageOpenRequest {
        target: PageOpenTarget::Stack(stack),
        url,
        request_id: None,
    });
}

fn connect(
    input: On<UiEvent<OnboardingConnect>>,
    views: Query<
        (
            &ChildOf,
            Has<super::SessionView>,
            Option<&crate::onboarding::KeyPending>,
        ),
        (With<SetupView>, Without<PrewarmedPage>),
    >,
    targets: Query<(), With<SetupTarget>>,
    If(state): If<Single<(&mut Draft, &Catalog)>>,
    projects: Query<ProjectsRootQuery, ProjectsRootFilter>,
    sessions: Query<(Entity, &crate::SessionId, Option<&crate::AgentId>), With<crate::Session>>,
    mut commands: Commands,
) {
    let Ok((parent, session_view, key_pending)) = views.get(input.event().page) else {
        return;
    };
    if session_view || targets.contains(parent.parent()) {
        return;
    }
    let (mut draft, catalog) = state.into_inner();
    if draft.starting || key_pending.is_some_and(|pending| pending.0) {
        return;
    }
    let agent_id = &input.event().payload.agent_id;
    if !catalog.0.iter().any(|agent| agent.id == *agent_id) {
        return;
    }
    let previous = sessions.iter().find(|(_, id, agent)| {
        id.0 == draft.session_id && agent.is_some_and(|agent| agent.0 == *agent_id)
    });
    draft.setup_started = true;
    draft.agent_id.clone_from(agent_id);
    draft.key_entry_requested = false;
    draft.paused = false;
    draft.failed = false;
    draft.dirty = true;
    commands.entity(parent.parent()).remove::<(
        vmux_contract::PendingPrompt,
        vmux_contract::PendingPromptAttachments,
    )>();
    if let Some((session, _, _)) = previous {
        commands.entity(parent.parent()).insert((
            vmux_ecs::EntityTarget::<crate::Session>::new(session),
            SetupTarget,
        ));
        commands.write_message(vmux_ecs::PageOpenRequest {
            target: PageOpenTarget::Stack(parent.parent()),
            url: String::from(SessionRouteUrl(&crate::Route::Setup, "vmux")),
            request_id: None,
        });
        return;
    }
    draft.session_id.clear();
    if let Some(agent) = catalog.0.iter().find(|agent| agent.id == *agent_id) {
        if draft.replies.len() == 64 {
            draft.replies.remove(0);
        }
        draft.replies.push(crate::onboarding::SetupReply {
            label_key: String::new(),
            value: agent.name.clone(),
        });
        draft.dirty = true;
    }
    let cwd = match projects
        .single()
        .map_err(vmux_profile::ProjectsRootError::from)
        .and_then(<&Path>::try_from)
    {
        Ok(path) => path.to_path_buf(),
        Err(error) => {
            tracing::warn!("agent setup cannot start: {error}");
            draft.failed = true;
            return;
        }
    };
    let request = StartRequest {
        create: crate::CreateRequest {
            cwd,
            agent: Some(crate::AgentId(agent_id.clone())),
            ..Default::default()
        },
        target: PageOpenTarget::Stack(parent.parent()),
        setup: true,
        ..Default::default()
    };
    draft.session_id.clone_from(&request.create.id.0);
    draft.starting = true;
    commands.write_message(request);
}

fn created(event: On<crate::Created>, If(mut draft): If<Single<&mut Draft>>) {
    if draft.session_id == event.event().id.0 {
        draft.starting = false;
    }
}

fn authentication_chosen(
    event: On<AuthenticationChosen>,
    sessions: Query<(&crate::SessionId, &crate::AgentId), With<crate::Session>>,
    If(mut draft): If<Single<&mut Draft>>,
) {
    let Ok((id, agent)) = sessions.get(event.entity) else {
        return;
    };
    if draft.setup_started && !draft.paused && draft.session_id == id.0 && draft.agent_id == agent.0
    {
        draft.key_entry_requested = false;
        if draft.replies.len() == 64 {
            draft.replies.remove(0);
        }
        draft.replies.push(crate::onboarding::SetupReply {
            label_key: "onboarding-connect".to_string(),
            value: String::new(),
        });
        draft.dirty = true;
    }
}

fn request_key(
    event: On<UiEvent<ChatKeyEntryChanged>>,
    views: super::SessionViews,
    sessions: Query<
        (&crate::SessionId, &crate::AgentId, &crate::Authentication),
        With<crate::Session>,
    >,
    If(state): If<Single<(&mut Draft, &Catalog)>>,
) {
    let Some(session) = views.session(event.page) else {
        return;
    };
    let Ok((id, agent, authentication)) = sessions.get(session) else {
        return;
    };
    if !authentication.active || authentication.pending {
        return;
    }
    let (mut draft, catalog) = state.into_inner();
    if !draft.setup_started
        || draft.paused
        || draft.session_id != id.0
        || draft.agent_id != agent.0
        || !catalog
            .0
            .iter()
            .any(|agent| agent.id == draft.agent_id && !agent.key_variable.is_empty())
    {
        return;
    }
    if draft.key_entry_requested == event.requested {
        return;
    }
    draft.key_entry_requested = event.requested;
    draft.dirty = true;
    if event.requested {
        if draft.replies.len() == 64 {
            draft.replies.remove(0);
        }
        draft.replies.push(crate::onboarding::SetupReply {
            label_key: "onboarding-use-key".to_string(),
            value: String::new(),
        });
    }
}

fn cancelled(
    input: On<UiEvent<crate::onboarding::ChatCancelSetup>>,
    views: super::SessionViews,
    sessions: Query<&crate::SessionId, With<crate::Session>>,
    If(mut draft): If<Single<&mut Draft>>,
) {
    let Some(session) = views.session(input.event().page) else {
        return;
    };
    let Ok(id) = sessions.get(session) else {
        return;
    };
    if draft.session_id == id.0 {
        draft.paused = true;
        draft.dirty = true;
    }
}

fn resumed(
    input: On<UiEvent<crate::event::ChatRetrySession>>,
    views: super::SessionViews,
    sessions: Query<&crate::SessionId, With<crate::Session>>,
    If(mut draft): If<Single<&mut Draft>>,
) {
    let Some(session) = views.session(input.event().page) else {
        return;
    };
    let Ok(id) = sessions.get(session) else {
        return;
    };
    if draft.session_id == id.0 {
        draft.paused = false;
        draft.dirty = true;
    }
}

fn choose_agent(
    input: On<UiEvent<OnboardingChooseAgent>>,
    parents: Query<&ChildOf, (With<SetupView>, With<super::SessionView>)>,
    targets: Query<&vmux_ecs::EntityTarget<crate::Session>, With<SetupTarget>>,
    sessions: Query<(&crate::SessionId, &crate::AgentId), With<crate::Session>>,
    If(mut draft): If<Single<&mut Draft>>,
    mut commands: Commands,
) {
    let view = input.event().page;
    let Ok(parent) = parents.get(view) else {
        return;
    };
    let Ok(target) = targets.get(parent.parent()) else {
        return;
    };
    let Ok((id, agent)) = sessions.get(Entity::from(*target)) else {
        return;
    };
    if draft.session_id != id.0 || draft.agent_id != agent.0 {
        return;
    }
    draft.paused = true;
    draft.dirty = true;
    commands.trigger(UiEvent {
        page: view,
        payload: crate::onboarding::ChatCancelSetup,
    });
    commands
        .entity(parent.parent())
        .remove::<(SetupTarget, vmux_ecs::EntityTarget<crate::Session>)>();
    commands
        .entity(view)
        .remove::<(super::SessionView, super::ChatSynced)>();
}
