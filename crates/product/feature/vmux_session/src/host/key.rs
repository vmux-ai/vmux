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
                ChatListChooseRequest,
                ChatComposerMenuRequest,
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
        selection.close_composer_menu();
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
        let draft = composer.draft().to_string();
        let effect = composer.effect(draft, true);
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
        if let Some(list) = lists.active(webview, composer.draft())
            && let Ok(mut selection) = selections.get_mut(webview)
            && let Some(state) = selection.project(&list)
        {
            commands.trigger(
                vmux_ecs::UiStateWrite::<crate::state::ChatUiState>::from_event(webview, &state),
            );
        }
        let state = lists.selector(webview, composer.draft());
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
    if !bindings.contains(trigger.event().command()) {
        return;
    }
    let caller = trigger.event().invocation().caller;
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
    commands.trigger(UiInput {
        webview: caller,
        payload: ChatSubmit {
            text: composer.draft().trim().to_string(),
        },
    });
}

fn dismiss_command(
    trigger: On<CommandDispatch>,
    bindings: Query<(), With<ChatDismissSelectorBinding>>,
    mut commands: Commands,
) {
    if !bindings.contains(trigger.event().command()) {
        return;
    }
    commands.trigger(DismissSelector {
        target: trigger.event().invocation().caller,
    });
}

fn dismiss_input(trigger: On<UiInput<ChatDismissSelectorRequest>>, mut commands: Commands) {
    commands.trigger(DismissSelector {
        target: trigger.event().webview,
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
            selection.close_composer_menu();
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
            let draft = composer.draft().to_string();
            let effect = composer.effect(draft, true);
            commands.trigger(
                vmux_ecs::UiStateWrite::<crate::state::ChatUiState>::from_event(caller, &effect),
            );
        }
        return;
    }
    if let Ok(mut composer) = composers.get_mut(caller)
        && let Some(effect) = composer.dismiss_selector()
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
    let caller = trigger.event().invocation().caller;
    if !bindings.contains(trigger.event().command()) || !views.contains(caller) {
        return;
    }
    commands.trigger(UiInput {
        webview: caller,
        payload: ChatEscape,
    });
}

fn cancel(
    trigger: On<CommandDispatch>,
    bindings: Query<(), With<ChatCancelBinding>>,
    views: Query<(), With<SessionView>>,
    mut commands: Commands,
) {
    let caller = trigger.event().invocation().caller;
    if !bindings.contains(trigger.event().command()) || !views.contains(caller) {
        return;
    }
    commands.trigger(UiInput {
        webview: caller,
        payload: ChatCancel,
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::{ChatComposerEffect, ModelOptionEntry, ModelState};
    use crate::state::ChatUiState;
    use bevy::MinimalPlugins;
    use vmux_command::CommandInvocation;
    use vmux_ecs::UiStateWrite;

    #[derive(Resource, Default)]
    struct ListSelections(Vec<(Entity, ChatListKind, u32)>);

    impl ListSelections {
        fn record(trigger: On<UiStateWrite<ChatUiState>>, mut selections: ResMut<Self>) {
            let Some(state) = trigger.event().update().list_selection else {
                return;
            };
            selections
                .0
                .push((trigger.event().webview(), state.kind, state.index));
        }
    }

    #[derive(Resource, Default)]
    struct ChoiceNumbers(Vec<(Entity, u32)>);

    impl ChoiceNumbers {
        fn record(trigger: On<UiInput<ChatChoiceSelected>>, mut choices: ResMut<Self>) {
            choices
                .0
                .push((trigger.event().webview, trigger.event().payload.index));
        }
    }

    #[derive(Resource, Default)]
    struct ComposerEffects(Vec<(Entity, ChatComposerEffect)>);

    impl ComposerEffects {
        fn record(trigger: On<UiStateWrite<ChatUiState>>, mut effects: ResMut<Self>) {
            let Some(effect) = trigger.event().update().composer_effect.clone() else {
                return;
            };
            effects.0.push((trigger.event().webview(), effect));
        }
    }

    #[derive(Resource, Default)]
    struct ComposerMenus(Vec<(Entity, ChatComposerMenuState)>);

    impl ComposerMenus {
        fn record(trigger: On<UiStateWrite<ChatUiState>>, mut menus: ResMut<Self>) {
            let Some(menu) = trigger.event().update().composer_menu.clone() else {
                return;
            };
            menus.0.push((trigger.event().webview(), menu));
        }
    }

    #[derive(Resource, Default)]
    struct BranchRequests(Vec<Entity>);

    impl BranchRequests {
        fn record(trigger: On<UiInput<ChatBranchesRequest>>, mut requests: ResMut<Self>) {
            requests.0.push(trigger.event().webview);
        }
    }

    #[derive(Resource, Default)]
    struct WorkspaceRequests(Vec<Entity>);

    impl WorkspaceRequests {
        fn record(trigger: On<UiInput<ChatSelectWorkspace>>, mut requests: ResMut<Self>) {
            requests.0.push(trigger.event().webview);
        }
    }

    struct Echo;

    impl Echo {
        fn app() -> App {
            let mut app = App::new();
            app.add_plugins((
                MinimalPlugins,
                FeaturePlugin::<crate::Feature>::default(),
                ChatKeyPlugin,
            ))
            .init_resource::<bevy_cef::prelude::BinIpcEventRawBuffer>()
            .init_resource::<ListSelections>()
            .init_resource::<ChoiceNumbers>()
            .init_resource::<ComposerEffects>()
            .init_resource::<ComposerMenus>()
            .init_resource::<BranchRequests>()
            .add_observer(ListSelections::record)
            .add_observer(ChoiceNumbers::record)
            .add_observer(ComposerEffects::record)
            .add_observer(ComposerMenus::record)
            .add_observer(BranchRequests::record);
            app.update();
            app
        }

        fn issue(app: &mut App, caller: Entity, id: &str) {
            app.world_mut()
                .resource_mut::<bevy_ecs::message::Messages<CommandInvocation>>()
                .write(CommandInvocation::new(caller, id));
            app.update();
        }
    }

    #[test]
    fn a_resolved_key_reaches_only_the_page_that_sent_it() {
        let mut app = Echo::app();
        let pressed = app
            .world_mut()
            .spawn((
                ComposerState::default(),
                ChatListSelection::default(),
                PendingAgentChoice {
                    session_entity: Entity::PLACEHOLDER,
                    question: "pick".to_string(),
                    options: vec!["one".to_string(), "two".to_string()],
                },
            ))
            .id();
        let other = app
            .world_mut()
            .spawn((
                ComposerState::default(),
                ChatListSelection::default(),
                PendingAgentChoice {
                    session_entity: Entity::PLACEHOLDER,
                    question: "other".to_string(),
                    options: vec!["one".to_string(), "two".to_string()],
                },
            ))
            .id();

        Echo::issue(&mut app, pressed, "chat_list_next");

        assert_eq!(
            app.world().resource::<ListSelections>().0,
            vec![(pressed, ChatListKind::Choice, 1)]
        );
        assert!(
            !app.world()
                .resource::<ListSelections>()
                .0
                .iter()
                .any(|(entity, _, _)| *entity == other)
        );
    }

    #[test]
    fn a_numbered_choice_carries_its_index() {
        let mut app = Echo::app();
        let page = app
            .world_mut()
            .spawn((
                ComposerState::default(),
                ChatListSelection::default(),
                PendingAgentChoice {
                    session_entity: Entity::PLACEHOLDER,
                    question: "pick".to_string(),
                    options: vec!["one".to_string(), "two".to_string()],
                },
            ))
            .id();

        Echo::issue(&mut app, page, "chat_choice_2");

        assert_eq!(app.world().resource::<ChoiceNumbers>().0, vec![(page, 1)]);
    }

    #[test]
    fn choice_arrows_and_enter_are_resolved_in_host_ecs() {
        let mut app = Echo::app();
        let page = app
            .world_mut()
            .spawn((
                ComposerState::default(),
                ChatListSelection::default(),
                PendingAgentChoice {
                    session_entity: Entity::PLACEHOLDER,
                    question: "pick".to_string(),
                    options: vec!["one".to_string(), "two".to_string()],
                },
            ))
            .id();

        Echo::issue(&mut app, page, "chat_list_next");
        Echo::issue(&mut app, page, "chat_list_choose");

        assert_eq!(app.world().resource::<ChoiceNumbers>().0, vec![(page, 1)]);
    }

    #[test]
    fn pointer_choice_uses_the_same_host_selection_path() {
        let mut app = Echo::app();
        let page = app
            .world_mut()
            .spawn((
                ComposerState::default(),
                ChatListSelection::default(),
                PendingAgentChoice {
                    session_entity: Entity::PLACEHOLDER,
                    question: "pick".to_string(),
                    options: vec!["one".to_string(), "two".to_string()],
                },
            ))
            .id();

        app.world_mut().trigger(UiInput {
            webview: page,
            payload: ChatListChooseRequest { index: 1 },
        });
        app.world_mut().flush();

        assert_eq!(app.world().resource::<ChoiceNumbers>().0, vec![(page, 1)]);
    }

    #[test]
    fn selector_filtering_is_projected_by_host_ecs() {
        let mut app = Echo::app();
        let page = app
            .world_mut()
            .spawn((
                SessionView,
                ModelPickerProjection(ModelState {
                    models: vec![
                        ModelOptionEntry {
                            id: "claude-sonnet".into(),
                            name: "Sonnet".into(),
                            description: "Balanced".into(),
                        },
                        ModelOptionEntry {
                            id: "claude-opus".into(),
                            name: "Opus".into(),
                            description: "Most capable".into(),
                        },
                    ],
                    ..Default::default()
                }),
            ))
            .id();
        app.world_mut()
            .get_mut::<ComposerState>(page)
            .unwrap()
            .update("/model son");

        app.update();

        let selector = &app.world().get::<ChatSelectorProjection>(page).unwrap().0;
        assert_eq!(selector.active, Some(ChatListKind::Model));
        assert_eq!(selector.models.len(), 1);
        assert_eq!(selector.models[0].id, "claude-sonnet");
    }

    #[test]
    fn ui_dismissal_uses_host_composer_state() {
        let mut app = Echo::app();
        let page = app.world_mut().spawn(SessionView).id();
        app.world_mut()
            .get_mut::<ComposerState>(page)
            .unwrap()
            .update("/resume previous");

        app.world_mut().trigger(UiInput {
            webview: page,
            payload: ChatDismissSelectorRequest,
        });
        app.world_mut().flush();

        let effects = &app.world().resource::<ComposerEffects>().0;
        assert_eq!(effects.len(), 1);
        assert_eq!(effects[0].0, page);
        assert!(effects[0].1.draft.is_empty());
        assert!(effects[0].1.focus);
    }

    #[test]
    fn composer_menu_is_host_authoritative() {
        let mut app = Echo::app();
        let page = app.world_mut().spawn(SessionView).id();

        app.world_mut().trigger(UiInput {
            webview: page,
            payload: ChatComposerMenuRequest {
                menu: Some(ChatComposerMenuKind::Branch),
                index: 2,
            },
        });
        app.world_mut().flush();
        app.world_mut().trigger(UiInput {
            webview: page,
            payload: ChatComposerMenuRequest {
                menu: Some(ChatComposerMenuKind::Branch),
                index: 2,
            },
        });
        app.world_mut().flush();

        let menus = &app.world().resource::<ComposerMenus>().0;
        assert_eq!(menus.len(), 2);
        assert_eq!(menus[0].0, page);
        assert_eq!(menus[0].1.menu, Some(ChatComposerMenuKind::Branch));
        assert_eq!(menus[0].1.index, 2);
        assert_eq!(menus[1].1.menu, None);
        assert_eq!(app.world().resource::<BranchRequests>().0, vec![page]);
    }

    #[test]
    fn composer_selection_dispatches_to_its_page_and_restores_the_draft() {
        let mut app = Echo::app();
        app.init_resource::<WorkspaceRequests>()
            .add_observer(WorkspaceRequests::record);
        let page = app
            .world_mut()
            .spawn((
                SessionView,
                ChatComposerContext(crate::event::ComposerContext::default()),
            ))
            .id();
        app.world_mut()
            .get_mut::<ComposerState>(page)
            .unwrap()
            .update("keep this draft");
        app.world_mut().trigger(UiInput {
            webview: page,
            payload: ChatComposerMenuRequest {
                menu: Some(ChatComposerMenuKind::Project),
                index: 0,
            },
        });
        app.world_mut().flush();
        app.world_mut().resource_mut::<ComposerEffects>().0.clear();
        app.world_mut().trigger(UiInput {
            webview: page,
            payload: ChatListChooseRequest { index: 0 },
        });
        app.world_mut().flush();
        assert_eq!(app.world().resource::<WorkspaceRequests>().0, vec![page]);
        let menus = &app.world().resource::<ComposerMenus>().0;
        assert_eq!(menus.last().unwrap().0, page);
        assert!(menus.last().unwrap().1.menu.is_none());
        let effects = &app.world().resource::<ComposerEffects>().0;
        assert_eq!(effects.len(), 1);
        assert_eq!(effects[0].0, page);
        assert_eq!(effects[0].1.draft, "keep this draft");
        assert!(effects[0].1.focus);
    }
}
