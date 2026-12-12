use super::composer::{ComposerChanged, ComposerState};
#[cfg(test)]
use super::model::ModelPickerProjection;
use super::session::SessionView;
#[cfg(test)]
use super::session::{ChatComposerContext, PendingAgentChoice};
#[cfg(test)]
use crate::event::{
    ChatBranchesRequest, ChatChoiceSelected, ChatComposerMenuKind, ChatListKind,
    ChatSelectWorkspace,
};
use crate::event::{
    ChatCancel, ChatComposerMenuRequest, ChatComposerMenuState, ChatDismissSelectorRequest,
    ChatEscape, ChatListChooseRequest, ChatListSelectionChanged, ChatSubmit,
};
use bevy_app::{App, Plugin, Update};
#[cfg(test)]
use bevy_cef::prelude::UiInput;
use bevy_ecs::prelude::*;
use vmux_command::{CommandDispatch, CommandRuntimePlugin};
#[cfg(test)]
use vmux_feature::manifest::FeaturePlugin;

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
        if !app.is_plugin_added::<CommandRuntimePlugin>() {
            app.add_plugins(CommandRuntimePlugin);
        }
        app.add_plugins((
            bevy_cef::prelude::UiEventPlugin::<(
                ChatListSelectionChanged,
                ChatComposerMenuRequest,
            )>::default(),
            vmux_ecs::UiIpcEventPlugin::<(
                ChatListChooseRequest,
                ChatDismissSelectorRequest,
            )>::default(),
            DispatchPlugin,
            NavigationPlugin,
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

impl ChatLists<'_, '_> {
    pub(super) fn finish_composer_menu(
        &self,
        caller: Entity,
        selection: &mut ChatListSelection,
        composer: &mut ComposerState,
        commands: &mut Commands,
    ) {
        types::ChatListSelectionMut(selection).close_composer_menu();
        commands
            .entity(caller)
            .insert(ActiveComposerMenu::default());
        commands.trigger(
            vmux_ecs::UiStateWrite::<crate::state::ChatUiState>::from_event(
                caller,
                &ChatComposerMenuState {
                    menu: None,
                    index: 0,
                },
            ),
        );
        let draft = super::composer::ComposerStateOps(composer)
            .draft()
            .to_string();
        let effect = super::composer::ComposerStateMut(composer).effect(draft, true);
        commands.trigger(
            vmux_ecs::UiStateWrite::<crate::state::ChatUiState>::from_event(caller, &effect),
        );
    }
}

fn project_selector(
    lists: ChatLists,
    composers: Query<&ComposerState>,
    mut projections: Query<(Entity, &mut ChatSelectorProjection), With<SessionView>>,
    mut selections: Query<&mut ChatListSelection>,
    mut commands: Commands,
) {
    for (webview, mut projection) in &mut projections {
        let Ok(composer) = composers.get(webview) else {
            continue;
        };
        if let Some(list) =
            lists.active(webview, super::composer::ComposerStateOps(composer).draft())
            && let Ok(mut selection) = selections.get_mut(webview)
            && let Some(state) = types::ChatListSelectionMut(&mut selection).project(&list)
        {
            commands.trigger(
                vmux_ecs::UiStateWrite::<crate::state::ChatUiState>::from_event(webview, &state),
            );
        }
        let state = lists.selector(webview, super::composer::ComposerStateOps(composer).draft());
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
            text: super::composer::ComposerStateOps(composer)
                .draft()
                .trim()
                .to_string(),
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
    mut composers: Query<&mut ComposerState, With<SessionView>>,
    mut selections: Query<&mut ChatListSelection>,
    mut commands: Commands,
) {
    let caller = trigger.event_target();
    if let Ok(menu) = menus.get(caller)
        && menu.menu.is_some()
    {
        commands
            .entity(caller)
            .insert(ActiveComposerMenu::default());
        if let Ok(mut selection) = selections.get_mut(caller) {
            types::ChatListSelectionMut(&mut selection).close_composer_menu();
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
        if let Ok(mut composer) = composers.get_mut(caller) {
            let draft = super::composer::ComposerStateOps(&composer)
                .draft()
                .to_string();
            let effect = super::composer::ComposerStateMut(&mut composer).effect(draft, true);
            commands.trigger(
                vmux_ecs::UiStateWrite::<crate::state::ChatUiState>::from_event(caller, &effect),
            );
        }
        return;
    }
    if let Ok(mut composer) = composers.get_mut(caller)
        && let Some(effect) = super::composer::ComposerStateMut(&mut composer).dismiss_selector()
    {
        commands.trigger(
            vmux_ecs::UiStateWrite::<crate::state::ChatUiState>::from_event(caller, &effect),
        );
        commands.trigger(ComposerChanged::new(caller));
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
