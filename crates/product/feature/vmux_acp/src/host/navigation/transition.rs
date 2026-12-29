use bevy_ecs::prelude::*;
use vmux_contract::launcher::{StartInlineTransition, StartInlineTransitionView};
use vmux_contract::session::Route;
use vmux_contract::session::event::{ChatSnapshot, ChatTranscriptState};
use vmux_contract::session::state::{ChatUiState, SessionDetailUiState};
use vmux_contract::session::surface::{SessionManagerView, SessionView};
use vmux_ecs::{PageMetadata, PageOpenId, UiState};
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

pub(super) struct CaptureTransitionSnapshot {
    pub(super) view: Entity,
}

impl Command for CaptureTransitionSnapshot {
    type Out = ();

    fn apply(self, world: &mut World) {
        let Ok(entity) = world.get_entity(self.view) else {
            return;
        };
        if entity.contains::<InlineTransitionSnapshot>() {
            return;
        }
        let snapshot = InlineTransitionSnapshot {
            metadata: entity.get::<PageMetadata>().cloned(),
            session_view: entity.contains::<SessionView>(),
            session_manager_view: entity.contains::<SessionManagerView>(),
            transition_view: entity.contains::<StartInlineTransitionView>(),
            hosts_launcher: entity.contains::<vmux_contract::launcher::HostsLauncher>(),
            page_ready: entity.contains::<vmux_ecs::page::PageReady>(),
            chat_state: entity
                .get::<UiState<ChatUiState>>()
                .map(|state| state.retained.as_ref().cloned()),
            detail_state: entity
                .get::<UiState<SessionDetailUiState>>()
                .map(|state| state.retained.as_ref().cloned()),
        };
        world.entity_mut(self.view).insert(snapshot);
    }
}

pub(super) struct BeginInlineTransition {
    pub(super) route: Route,
    pub(super) url: String,
    pub(super) stack: Entity,
    pub(super) navigation: PageOpenId,
    pub(super) view: Entity,
}

impl Command for BeginInlineTransition {
    type Out = ();

    fn apply(self, world: &mut World) {
        CaptureTransitionSnapshot { view: self.view }.apply(world);
        let already_session = world.get_entity(self.view).is_ok_and(|entity| {
            entity.contains::<SessionView>()
                && !entity.contains::<SessionManagerView>()
                && !entity.contains::<StartInlineTransitionView>()
                && !entity.contains::<vmux_contract::launcher::HostsLauncher>()
        });
        let metadata = PageMetadata::from(TransitionTarget(&self.route, &self.url));
        if let Ok(mut target) = world.get_entity_mut(self.view) {
            target
                .insert((metadata, SessionView, PreparingAgentChatView))
                .remove::<(
                    SessionManagerView,
                    StartInlineTransitionView,
                    vmux_contract::launcher::HostsLauncher,
                )>();
            if !already_session {
                target.remove::<vmux_ecs::page::PageReady>();
            }
        }
        world.trigger(vmux_ecs::UiStateWrite::<ChatUiState>::from_event(
            self.view,
            &ChatSnapshot {
                transcript_loading: true,
                ..Default::default()
            },
        ));
        world.trigger(vmux_ecs::UiStateWrite::<ChatUiState>::from_event(
            self.view,
            &ChatTranscriptState::default(),
        ));
        world.trigger(vmux_ecs::UiStateWrite::<SessionDetailUiState>::from_event(
            self.view,
            &SessionDetailUiState::default(),
        ));
        if let Ok(mut stack) = world.get_entity_mut(self.stack) {
            stack.insert(StartInlineTransition {
                webview: self.view,
                navigation: Some(self.navigation),
            });
        }
    }
}

pub(super) struct TransitionTarget<'a>(pub(super) &'a Route, pub(super) &'a str);

impl From<TransitionTarget<'_>> for PageMetadata {
    fn from(target: TransitionTarget<'_>) -> Self {
        match target.0 {
            Route::Setup => PageMetadata {
                url: Route::Setup.url("vmux"),
                title: translate("onboarding-setup"),
                ..Default::default()
            },
            Route::Manager => PageMetadata {
                url: vmux_contract::session::SessionManagerRoute(target.1)
                    .canonical_url()
                    .unwrap_or_else(|| Route::Manager.url("vmux")),
                title: translate("sessions-title"),
                ..Default::default()
            },
            Route::Session(id) => PageMetadata {
                url: Route::Session(id.clone()).url("vmux"),
                title: id.0.clone(),
                ..Default::default()
            },
            Route::Provider { .. } => PageMetadata {
                url: target.1.to_string(),
                title: translate("sessions-title"),
                ..Default::default()
            },
        }
    }
}

#[cfg(test)]
impl TransitionTarget<'_> {
    pub(super) fn metadata(self) -> PageMetadata {
        PageMetadata::from(self)
    }
}
