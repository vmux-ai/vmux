use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::launcher::{StartInlineTransition, StartInlineTransitionView};
use vmux_ecs::session::Route;
use vmux_ecs::session::event::{ChatSnapshot, ChatTranscriptState};
use vmux_ecs::session::state::{ChatUiState, SessionDetailUiState};
use vmux_ecs::session::surface::{SessionManagerView, SessionView};
use vmux_ecs::{PageMetadata, PageOpenTask, UiState};
use vmux_i18n::translate;

use super::PreparingAgentChatView;

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(super) struct AwaitingAgentTransitionPaint;

#[derive(Component, Clone)]
#[component(storage = "SparseSet")]
pub(in crate::host) struct InlineTransitionSnapshot {
    pub(super) metadata: Option<PageMetadata>,
    pub(super) session_view: bool,
    pub(super) session_manager_view: bool,
    pub(super) transition_view: bool,
    pub(super) hosts_launcher: bool,
    pub(super) page_ready: bool,
    pub(super) chat_state: Option<Option<ChatUiState>>,
    pub(super) detail_state: Option<Option<SessionDetailUiState>>,
}

#[derive(SystemParam)]
pub(super) struct TransitionProjection<'w, 's> {
    views: Query<
        'w,
        's,
        (
            Option<&'static PageMetadata>,
            Has<SessionView>,
            Has<SessionManagerView>,
            Has<StartInlineTransitionView>,
            Has<vmux_ecs::launcher::HostsLauncher>,
            Has<vmux_ecs::page::PageReady>,
            Option<&'static UiState<ChatUiState>>,
            Option<&'static UiState<SessionDetailUiState>>,
            Has<InlineTransitionSnapshot>,
        ),
    >,
    pub(super) commands: Commands<'w, 's>,
}

impl TransitionProjection<'_, '_> {
    pub(super) fn capture(&mut self, view: Entity) {
        if let Ok((
            metadata,
            session_view,
            session_manager_view,
            transition_view,
            hosts_launcher,
            page_ready,
            chat_state,
            detail_state,
            snapshot,
        )) = self.views.get(view)
            && !snapshot
        {
            self.commands.entity(view).insert(InlineTransitionSnapshot {
                metadata: metadata.cloned(),
                session_view,
                session_manager_view,
                transition_view,
                hosts_launcher,
                page_ready,
                chat_state: chat_state.map(|state| state.retained.as_ref().cloned()),
                detail_state: detail_state.map(|state| state.retained.as_ref().cloned()),
            });
        }
    }

    fn reset(&mut self, view: Entity) {
        self.commands
            .trigger(vmux_ecs::UiStateWrite::<ChatUiState>::from_event(
                view,
                &ChatSnapshot {
                    transcript_loading: true,
                    ..Default::default()
                },
            ));
        self.commands
            .trigger(vmux_ecs::UiStateWrite::<ChatUiState>::from_event(
                view,
                &ChatTranscriptState::default(),
            ));
        self.commands
            .trigger(vmux_ecs::UiStateWrite::<SessionDetailUiState>::from_event(
                view,
                &SessionDetailUiState::default(),
            ));
    }

    pub(super) fn start_transition(
        &mut self,
        route: &Route,
        task: &PageOpenTask,
        view: Entity,
        wake: Option<&vmux_ecs::JobWake>,
    ) {
        self.capture(view);
        let already_session = self.views.get(view).is_ok_and(
            |(
                _,
                session_view,
                session_manager_view,
                transition_view,
                hosts_launcher,
                _,
                _,
                _,
                _,
            )| {
                session_view && !session_manager_view && !transition_view && !hosts_launcher
            },
        );
        let metadata = TransitionTarget(route, &task.url).metadata();
        let mut target = self.commands.entity(view);
        target
            .insert((metadata, SessionView, PreparingAgentChatView))
            .remove::<(
                SessionManagerView,
                StartInlineTransitionView,
                vmux_ecs::launcher::HostsLauncher,
            )>();
        if !already_session {
            target.remove::<vmux_ecs::page::PageReady>();
        }
        self.reset(view);
        self.commands
            .entity(task.stack)
            .insert(StartInlineTransition {
                webview: view,
                navigation: Some(task.id),
            });
        if let Some(wake) = wake {
            wake.0.wake_by_ref();
        }
    }
}

pub(super) struct TransitionTarget<'a>(pub(super) &'a Route, pub(super) &'a str);

impl TransitionTarget<'_> {
    pub(super) fn metadata(self) -> PageMetadata {
        match self.0 {
            Route::Setup => PageMetadata {
                url: Route::Setup.url(),
                title: translate("onboarding-setup"),
                ..Default::default()
            },
            Route::Manager => PageMetadata {
                url: vmux_ecs::session::SessionManagerRoute(self.1)
                    .canonical_url()
                    .unwrap_or_else(|| Route::Manager.url()),
                title: translate("sessions-title"),
                ..Default::default()
            },
            Route::Session(id) => PageMetadata {
                url: Route::Session(id.clone()).url(),
                title: id.0.clone(),
                ..Default::default()
            },
            Route::Provider { .. } => PageMetadata {
                url: self.1.to_string(),
                title: translate("sessions-title"),
                ..Default::default()
            },
        }
    }
}
