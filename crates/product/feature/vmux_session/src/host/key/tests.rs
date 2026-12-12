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
        let Some(state) = vmux_ecs::UiStateWriteOps(trigger.event())
            .update()
            .list_selection
        else {
            return;
        };
        selections.0.push((
            vmux_ecs::UiStateWriteOps(trigger.event()).webview(),
            state.kind,
            state.index,
        ));
    }
}

#[derive(Resource, Default)]
struct ChoiceNumbers(Vec<(Entity, u32)>);

impl ChoiceNumbers {
    fn record(trigger: On<vmux_ecs::UiEvent<ChatChoiceSelected>>, mut choices: ResMut<Self>) {
        choices
            .0
            .push((trigger.event().page, trigger.event().payload.index));
    }
}

#[derive(Resource, Default)]
struct ComposerEffects(Vec<(Entity, ChatComposerEffect)>);

impl ComposerEffects {
    fn record(trigger: On<UiStateWrite<ChatUiState>>, mut effects: ResMut<Self>) {
        let Some(effect) = vmux_ecs::UiStateWriteOps(trigger.event())
            .update()
            .composer_effect
            .clone()
        else {
            return;
        };
        effects
            .0
            .push((vmux_ecs::UiStateWriteOps(trigger.event()).webview(), effect));
    }
}

#[derive(Resource, Default)]
struct ComposerMenus(Vec<(Entity, ChatComposerMenuState)>);

impl ComposerMenus {
    fn record(trigger: On<UiStateWrite<ChatUiState>>, mut menus: ResMut<Self>) {
        let Some(menu) = vmux_ecs::UiStateWriteOps(trigger.event())
            .update()
            .composer_menu
            .clone()
        else {
            return;
        };
        menus
            .0
            .push((vmux_ecs::UiStateWriteOps(trigger.event()).webview(), menu));
    }
}

#[derive(Resource, Default)]
struct BranchRequests(Vec<Entity>);

impl BranchRequests {
    fn record(trigger: On<vmux_ecs::UiEvent<ChatBranchesRequest>>, mut requests: ResMut<Self>) {
        requests.0.push(trigger.event().page);
    }
}

#[derive(Resource, Default)]
struct WorkspaceRequests(Vec<Entity>);

impl WorkspaceRequests {
    fn record(trigger: On<vmux_ecs::UiEvent<ChatSelectWorkspace>>, mut requests: ResMut<Self>) {
        requests.0.push(trigger.event().page);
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

    app.world_mut().trigger(vmux_ecs::UiEvent {
        page,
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
    super::super::composer::ComposerStateMut(
        &mut app.world_mut().get_mut::<ComposerState>(page).unwrap(),
    )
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
    super::super::composer::ComposerStateMut(
        &mut app.world_mut().get_mut::<ComposerState>(page).unwrap(),
    )
    .update("/resume previous");

    app.world_mut().trigger(vmux_ecs::UiEvent {
        page,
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

    app.world_mut().trigger(vmux_ecs::UiEvent {
        page,
        payload: ChatComposerMenuRequest {
            menu: Some(ChatComposerMenuKind::Branch),
            index: 2,
        },
    });
    app.world_mut().flush();
    app.world_mut().trigger(vmux_ecs::UiEvent {
        page,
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
    super::super::composer::ComposerStateMut(
        &mut app.world_mut().get_mut::<ComposerState>(page).unwrap(),
    )
    .update("keep this draft");
    app.world_mut().trigger(vmux_ecs::UiEvent {
        page,
        payload: ChatComposerMenuRequest {
            menu: Some(ChatComposerMenuKind::Project),
            index: 0,
        },
    });
    app.world_mut().flush();
    app.world_mut().resource_mut::<ComposerEffects>().0.clear();
    app.world_mut().trigger(vmux_ecs::UiEvent {
        page,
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
