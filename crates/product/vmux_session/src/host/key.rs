use super::composer::{ComposerApply, ComposerDismissSelector, ComposerState};
#[cfg(test)]
use super::model::ModelPickerProjection;
use super::session::SessionView;
#[cfg(test)]
use super::session::{ChatComposerContext, PendingAgentChoice};
#[cfg(test)]
use crate::event::{
    ChatBranchesRequest, ChatChoiceSelected, ChatComposerMenuKind, ChatSelectWorkspace,
};
use crate::event::{
    ChatCancel, ChatComposerMenuRequest, ChatComposerMenuState, ChatDismissSelectorRequest,
    ChatEscape, ChatListChooseRequest, ChatListKind, ChatListSelectionChanged,
    ChatListSelectionState, ChatSubmit,
};
use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
#[cfg(test)]
use vmux_manifest::command::CommandRuntimePlugin;
use vmux_manifest::command::{CommandBindingPlugin, CommandDispatch};
#[cfg(test)]
use vmux_manifest::manifest::ManifestPlugin;

use dispatch::DispatchPlugin;
use navigation::NavigationPlugin;
pub(super) use types::{ActiveComposerMenu, ChatListSelection, ChatSelectorProjection};
use types::{
    ChatCancelBinding, ChatDismissSelectorBinding, ChatInterruptBinding, ChatLists,
    ChatSubmitBinding, DismissSelector,
};

mod active;
mod dispatch;
mod navigation;
mod resolve;
mod selector;
mod types;

pub struct ChatKeyPlugin;

impl Plugin for ChatKeyPlugin {
    fn build(&self, app: &mut App) {
        app.register_required_components::<SessionView, ActiveComposerMenu>()
            .register_required_components::<SessionView, ChatListSelection>()
            .register_required_components::<SessionView, ChatSelectorProjection>()
            .add_plugins((
                vmux_ecs::UiIpcEventPlugin::<(
                    ChatListSelectionChanged,
                    ChatListChooseRequest,
                    ChatComposerMenuRequest,
                    ChatDismissSelectorRequest,
                )>::default(),
                DispatchPlugin,
                NavigationPlugin,
                CommandBindingPlugin {
                    registrations: &[
                        ChatSubmitBinding::COMMAND_BINDING,
                        ChatDismissSelectorBinding::COMMAND_BINDING,
                        ChatInterruptBinding::COMMAND_BINDING,
                        ChatCancelBinding::COMMAND_BINDING,
                    ],
                },
            ))
            .add_systems(Update, project_selector)
            .add_observer(submit)
            .add_observer(dismiss_command)
            .add_observer(dismiss_input)
            .add_observer(dismiss)
            .add_observer(interrupt)
            .add_observer(cancel);
    }
}

fn project_selector(
    lists: ChatLists,
    composers: Query<&ComposerState>,
    mut projections: Populated<(Entity, &mut ChatSelectorProjection), With<SessionView>>,
    mut selections: Query<&mut ChatListSelection>,
    mut commands: Commands,
) {
    for (webview, mut projection) in &mut projections {
        let Ok(composer) = composers.get(webview) else {
            continue;
        };
        if let Some(list) = lists.active(webview, &composer.draft)
            && let Ok(mut selection) = selections.get_mut(webview)
        {
            let same_list = selection.kind == Some(list.kind)
                && selection.composer_menu == list.composer_menu
                && selection.identity == list.identity;
            let previous_index = selection.index;
            if !same_list {
                selection.kind = Some(list.kind);
                selection.composer_menu = list.composer_menu;
                selection.identity.clone_from(&list.identity);
                selection.index = list.initial;
            }
            selection.index = selection.index.min(list.len.saturating_sub(1));
            if !same_list || previous_index != selection.index {
                commands.trigger(
                    vmux_ecs::UiStateWrite::<crate::state::ChatUiState>::from_event(
                        webview,
                        &ChatListSelectionState {
                            kind: list.kind,
                            index: selection.index as u32,
                        },
                    ),
                );
            }
        }
        let state = lists.selector(webview, &composer.draft);
        if projection.0 == state {
            continue;
        }
        projection.0 = state.clone();
        commands.trigger(
            vmux_ecs::UiStateWrite::<crate::state::ChatUiState>::from_event(webview, &state),
        );
    }
}

fn submit(
    trigger: On<CommandDispatch>,
    bindings: Query<(), With<ChatSubmitBinding>>,
    composers: Query<&ComposerState, With<SessionView>>,
    targets: super::session::SessionViews,
    sessions: Query<(
        &crate::Preparation,
        &crate::Authentication,
        Has<crate::SetupPending>,
    )>,
    mut commands: Commands,
) {
    if !bindings.contains(trigger.event().command) {
        return;
    }
    let caller = trigger.event().invocation.caller;
    if let Some(session) = targets.session(caller)
        && sessions
            .get(session)
            .is_ok_and(|(preparation, authentication, setup)| {
                setup
                    || preparation.phase != crate::PreparationPhase::Inactive
                    || authentication.active
            })
    {
        return;
    }
    let Ok(composer) = composers.get(caller) else {
        return;
    };
    commands.trigger(vmux_ecs::UiEvent {
        page: caller,
        payload: ChatSubmit {
            text: composer.draft.trim().to_string(),
        },
    });
}

fn dismiss_command(
    trigger: On<CommandDispatch>,
    bindings: Query<(), With<ChatDismissSelectorBinding>>,
    mut commands: Commands,
) {
    if !bindings.contains(trigger.event().command) {
        return;
    }
    commands.trigger(DismissSelector {
        target: trigger.event().invocation.caller,
    });
}

fn dismiss_input(
    trigger: On<vmux_ecs::UiEvent<ChatDismissSelectorRequest>>,
    mut commands: Commands,
) {
    commands.trigger(DismissSelector {
        target: trigger.event().page,
    });
}

fn dismiss(
    trigger: On<DismissSelector>,
    menus: Query<&ActiveComposerMenu>,
    mut selections: Query<&mut ChatListSelection>,
    views: Query<&ComposerState, With<SessionView>>,
    mut commands: Commands,
) {
    let caller = trigger.event_target();
    if let Ok(menu) = menus.get(caller)
        && menu.menu.is_some()
    {
        commands
            .entity(caller)
            .insert(ActiveComposerMenu::default());
        if let Ok(mut selection) = selections.get_mut(caller)
            && selection.kind == Some(ChatListKind::Composer)
        {
            selection.kind = None;
            selection.composer_menu = None;
            selection.identity.clear();
            selection.index = 0;
        }
        commands.trigger(
            vmux_ecs::UiStateWrite::<crate::state::ChatUiState>::from_event(
                caller,
                &ChatComposerMenuState {
                    menu: None,
                    index: 0,
                },
            ),
        );
        if let Ok(composer) = views.get(caller) {
            commands.trigger(ComposerApply {
                target: caller,
                draft: composer.draft.clone(),
                focus: true,
                notify: false,
            });
        }
        return;
    }
    if views.contains(caller) {
        commands.trigger(ComposerDismissSelector { target: caller });
    }
}

fn interrupt(
    trigger: On<CommandDispatch>,
    bindings: Query<(), With<ChatInterruptBinding>>,
    views: Query<(), With<SessionView>>,
    mut commands: Commands,
) {
    let caller = trigger.event().invocation.caller;
    if !bindings.contains(trigger.event().command) || !views.contains(caller) {
        return;
    }
    commands.trigger(vmux_ecs::UiEvent {
        page: caller,
        payload: ChatEscape,
    });
}

fn cancel(
    trigger: On<CommandDispatch>,
    bindings: Query<(), With<ChatCancelBinding>>,
    views: Query<(), With<SessionView>>,
    mut commands: Commands,
) {
    let caller = trigger.event().invocation.caller;
    if !bindings.contains(trigger.event().command) || !views.contains(caller) {
        return;
    }
    commands.trigger(vmux_ecs::UiEvent {
        page: caller,
        payload: ChatCancel,
    });
}

#[cfg(test)]
mod tests;
