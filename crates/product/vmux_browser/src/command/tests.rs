use super::dispatch::{CommandDispatchPlugin, HistoryGestureCooldown};
use super::side_sheet::SideSheetCommandPlugin;
use super::*;
use bevy::ecs::system::RunSystemOnce;
use vmux_cef::prelude::*;
use vmux_ecs::LastActivatedAt;
use vmux_ecs::page::HostHistory;
use vmux_ecs::page::HostHistoryObserve;
use vmux_ecs::{Active, PageMetadata, PageOpenRequest, PageOpenTarget, UiEvent};
use vmux_feature::command::{
    CommandDefinition, CommandInvocation, CommandMessagePlugin, CommandRuntimePlugin,
};
use vmux_flex::prelude::{Node, Val};
use vmux_layout::Browser;
use vmux_layout::event::{
    HeaderBackRequest, HeaderForwardRequest, SideSheetResizeEvent, SideSheetSectionRequest,
    SideSheetStackActivateRequest, SideSheetStackCloseRequest,
};
use vmux_layout::pane::Pane;
use vmux_layout::pane::PaneSplit;
use vmux_layout::settings::LayoutSettings;
use vmux_layout::side_sheet::{SideSheet, SideSheetPosition, SideSheetSectionsExpanded};
use vmux_layout::space::CurrentSpace;
use vmux_layout::space::{Space, SpaceId};
use vmux_layout::stack::CloseStackRequest;
use vmux_layout::stack::Stack;
use vmux_layout::tab::Tab;

#[derive(Resource, Default)]
struct CefNavigations(Vec<Entity>);

#[derive(Resource, Default)]
struct StoppedPages(Vec<Entity>);

impl StoppedPages {
    fn record(request: On<StopLoadingRequested>, mut pages: ResMut<Self>) {
        pages.0.push(request.event().webview);
    }
}

#[derive(Resource, Default)]
struct ReloadedPages(Vec<(Entity, NavigationOperation)>);

impl ReloadedPages {
    fn record(request: On<RequestReload>, mut pages: ResMut<Self>) {
        pages.0.push((request.webview, NavigationOperation::Reload));
    }

    fn record_ignore_cache(request: On<RequestReloadIgnoreCache>, mut pages: ResMut<Self>) {
        pages
            .0
            .push((request.webview, NavigationOperation::HardReload));
    }
}

#[test]
fn keyboard_reload_uses_the_selected_page_for_the_user_caller() {
    let mut fixture = NavArrow::over(HostHistory::default());
    fixture
        .app
        .init_resource::<ReloadedPages>()
        .add_observer(ReloadedPages::record)
        .add_observer(ReloadedPages::record_ignore_cache);
    let user = fixture
        .app
        .world_mut()
        .spawn(vmux_contract::team::User)
        .id();
    for id in ["browser_reload", "browser_hard_reload"] {
        fixture
            .app
            .world_mut()
            .write_message(CommandInvocation::new(user, id));
        fixture.app.update();
        fixture.app.update();
    }
    let unrelated = fixture.app.world_mut().spawn_empty().id();
    fixture
        .app
        .world_mut()
        .write_message(CommandInvocation::new(unrelated, "browser_reload"));
    fixture.app.update();
    fixture.app.update();
    assert_eq!(
        fixture.app.world().resource::<ReloadedPages>().0,
        [
            (fixture.view, NavigationOperation::Reload),
            (fixture.view, NavigationOperation::HardReload),
        ]
    );
}

#[test]
fn the_stop_command_reaches_the_selected_page() {
    let mut fixture = NavArrow::over(HostHistory::default());
    fixture
        .app
        .init_resource::<StoppedPages>()
        .add_observer(StoppedPages::record);
    fixture
        .app
        .world_mut()
        .write_message(NavigationRequest::focused(NavigationOperation::Stop));
    fixture.app.update();
    assert_eq!(
        fixture.app.world().resource::<StoppedPages>().0,
        [fixture.view]
    );
}

impl CefNavigations {
    fn record_back(trigger: On<RequestGoBack>, mut navigations: ResMut<Self>) {
        navigations.0.push(trigger.webview);
    }
}

#[test]
fn browser_mcp_definitions_are_the_dispatchable_command_set() {
    let mut definitions = crate::Feature::MANIFEST
        .manifest()
        .commands
        .iter()
        .cloned()
        .map(CommandDefinition::from)
        .collect::<Vec<_>>();
    definitions.retain(|definition| definition.id != "browser_open_history");
    let tools = definitions
        .iter()
        .filter_map(|definition| vmux_api::protocol::AgentCommandTool::try_from(definition).ok())
        .collect::<Vec<_>>();
    assert_eq!(
        tools
            .iter()
            .map(|tool| tool.name.as_str())
            .collect::<Vec<_>>(),
        [
            "browser_prev_page",
            "browser_next_page",
            "browser_reload",
            "browser_hard_reload",
            "browser_stop",
            "open_in_place",
            "browser_zoom_in",
            "browser_zoom_out",
            "browser_zoom_reset",
            "browser_dev_tools",
        ],
    );
    for tool in tools {
        let arguments = match tool.name.as_str() {
            "open_in_place" => serde_json::json!({"url": "https://vmux.ai"}),
            _ => serde_json::json!({}),
        };
        let invocation =
            CommandInvocation::new(Entity::PLACEHOLDER, tool.name).with_arguments(arguments);
        assert!(
            NavigationRequest::try_from(&invocation).is_ok()
                || OpenRequest::try_from(&invocation).is_ok()
                || ZoomRequest::try_from(&invocation).is_ok()
                || ShowDevToolsRequest::try_from(&invocation).is_ok()
        );
    }
}

struct NavArrow {
    app: App,
    view: Entity,
}

impl NavArrow {
    fn over(page: impl Bundle) -> Self {
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            vmux_ecs::UiIpcPlugin,
            CommandRuntimePlugin,
            vmux_ecs::PrimitivesPlugin,
            vmux_ecs::page::PagePlugin,
            CommandPlugin,
        ))
        .add_message::<PageOpenRequest>()
        .init_resource::<CefNavigations>()
        .add_observer(CefNavigations::record_back);

        let tab = app
            .world_mut()
            .spawn((Tab::default(), LastActivatedAt::now()))
            .id();
        let pane = app
            .world_mut()
            .spawn((Pane, LastActivatedAt::now(), ChildOf(tab)))
            .id();
        let stack = app
            .world_mut()
            .spawn((Stack::bundle(), LastActivatedAt::now(), ChildOf(pane)))
            .id();
        let view = app.world_mut().spawn((Browser, ChildOf(stack), page)).id();
        app.world_mut()
            .entity_mut(stack)
            .insert(vmux_layout::page_slot::Current::new(
                Some(view),
                PageMetadata::default(),
            ));
        app.world_mut().spawn(
            vmux_layout::active_pane::ActiveStack {
                tab: Some(tab),
                pane: Some(pane),
                stack: Some(stack),
            }
            .local_bundle(),
        );

        Self { app, view }
    }

    fn over_a_hosted_page() -> Self {
        let mut fixture = Self::over(HostHistory::default());
        for url in ["file:///a.rs", "file:///b.rs"] {
            fixture.app.world_mut().write_message(HostHistoryObserve {
                webview: fixture.view,
                url: url.to_string(),
                top_line: 0,
            });
            fixture.app.update();
        }
        fixture
    }

    fn pressed_back(&mut self) {
        self.app.world_mut().trigger(UiEvent::<HeaderBackRequest> {
            page: Entity::PLACEHOLDER,
            payload: HeaderBackRequest,
        });
        self.app.update();
        self.app.update();
    }

    fn walked_back(&self) -> bool {
        self.app
            .world()
            .get::<HostHistory>(self.view)
            .is_some_and(|history| history.cursor + 1 < history.entries.len())
    }

    fn cef_navigations(&self) -> Vec<Entity> {
        self.app.world().resource::<CefNavigations>().0.clone()
    }

    fn another_hosted_page(&mut self) -> Entity {
        let stack = self.app.world().get::<ChildOf>(self.view).unwrap().parent();
        let pane = self.app.world().get::<ChildOf>(stack).unwrap().parent();
        let tab = self.app.world().get::<ChildOf>(pane).unwrap().parent();
        let other_pane = self
            .app
            .world_mut()
            .spawn((Pane, LastActivatedAt::now(), ChildOf(tab)))
            .id();
        let other_stack = self
            .app
            .world_mut()
            .spawn((Stack::bundle(), LastActivatedAt::now(), ChildOf(other_pane)))
            .id();
        let view = self
            .app
            .world_mut()
            .spawn((Browser, HostHistory::default(), ChildOf(other_stack)))
            .id();
        self.app
            .world_mut()
            .entity_mut(other_stack)
            .insert(vmux_layout::page_slot::Current::new(
                Some(view),
                PageMetadata::default(),
            ));
        for url in ["file:///other-a.rs", "file:///other-b.rs"] {
            self.app.world_mut().write_message(HostHistoryObserve {
                webview: view,
                url: url.to_string(),
                top_line: 0,
            });
            self.app.update();
        }
        view
    }

    fn swiped_back(&mut self, view: Entity) {
        self.app
            .world_mut()
            .write_message(NavigationRequest::surface(view, NavigationOperation::Back));
        self.app.update();
        self.app.update();
    }
}

#[test]
fn one_message_batch_accepts_only_one_history_gesture_per_stack() {
    let mut arrow = NavArrow::over_a_hosted_page();
    for operation in [
        NavigationOperation::Back,
        NavigationOperation::Back,
        NavigationOperation::Forward,
    ] {
        arrow
            .app
            .world_mut()
            .write_message(NavigationRequest::surface(arrow.view, operation));
    }
    arrow.app.update();
    arrow.app.update();
    assert!(arrow.walked_back());
    assert!(arrow.cef_navigations().is_empty());
}

#[test]
fn history_gesture_cooldowns_do_not_cross_stack_owners() {
    let mut arrow = NavArrow::over_a_hosted_page();
    let other = arrow.another_hosted_page();
    for view in [arrow.view, other] {
        arrow
            .app
            .world_mut()
            .write_message(NavigationRequest::surface(view, NavigationOperation::Back));
    }
    arrow.app.update();
    arrow.app.update();
    assert!(arrow.walked_back());
    assert!(
        (arrow.app.world().get::<HostHistory>(other).unwrap().cursor + 1
            < arrow
                .app
                .world()
                .get::<HostHistory>(other)
                .unwrap()
                .entries
                .len())
    );
    assert!(arrow.cef_navigations().is_empty());
}

#[test]
fn toolbar_navigation_bypasses_the_gesture_cooldown() {
    let mut arrow = NavArrow::over_a_hosted_page();
    arrow.swiped_back(arrow.view);
    arrow
        .app
        .world_mut()
        .trigger(UiEvent::<HeaderForwardRequest> {
            page: Entity::PLACEHOLDER,
            payload: HeaderForwardRequest,
        });
    arrow.app.update();
    arrow.app.update();
    assert!(!arrow.walked_back());
    assert!(
        (arrow
            .app
            .world()
            .get::<HostHistory>(arrow.view)
            .unwrap()
            .cursor
            > 0)
    );
}

#[test]
fn expired_history_gesture_cooldown_allows_the_next_direction() {
    let mut arrow = NavArrow::over_a_hosted_page();
    arrow.swiped_back(arrow.view);
    let stack = arrow
        .app
        .world()
        .get::<ChildOf>(arrow.view)
        .unwrap()
        .parent();
    arrow
        .app
        .world_mut()
        .get_mut::<HistoryGestureCooldown>(stack)
        .unwrap()
        .0 = Some(std::time::Instant::now() - std::time::Duration::from_millis(650));
    arrow
        .app
        .world_mut()
        .write_message(NavigationRequest::surface(
            arrow.view,
            NavigationOperation::Forward,
        ));
    arrow.app.update();
    arrow.app.update();
    assert!(!arrow.walked_back());
    assert!(
        (arrow
            .app
            .world()
            .get::<HostHistory>(arrow.view)
            .unwrap()
            .cursor
            > 0)
    );
}

#[test]
fn a_swipe_moves_the_source_panes_host_history_without_changing_the_focused_pane() {
    let mut arrow = NavArrow::over_a_hosted_page();
    let source = arrow.another_hosted_page();
    arrow.swiped_back(source);
    assert!(!arrow.walked_back());
    assert!(
        (arrow.app.world().get::<HostHistory>(source).unwrap().cursor + 1
            < arrow
                .app
                .world()
                .get::<HostHistory>(source)
                .unwrap()
                .entries
                .len())
    );
    assert!(arrow.cef_navigations().is_empty());
}

#[test]
fn a_swipe_from_a_replaced_or_blocked_surface_is_ignored() {
    let mut arrow = NavArrow::over_a_hosted_page();
    arrow
        .app
        .world_mut()
        .entity_mut(arrow.view)
        .insert(BinIpcBlocked);
    arrow.swiped_back(arrow.view);
    assert!(!arrow.walked_back());
    arrow
        .app
        .world_mut()
        .entity_mut(arrow.view)
        .remove::<BinIpcBlocked>();
    let stack = arrow
        .app
        .world()
        .get::<ChildOf>(arrow.view)
        .unwrap()
        .parent();
    let current = arrow.app.world_mut().spawn((Browser, ChildOf(stack))).id();
    arrow
        .app
        .world_mut()
        .entity_mut(stack)
        .insert(vmux_layout::page_slot::Current::new(
            Some(current),
            PageMetadata::default(),
        ));
    arrow.swiped_back(arrow.view);
    assert!(!arrow.walked_back());
    assert!(arrow.cef_navigations().is_empty());
}

#[test]
fn momentum_from_a_new_document_cannot_navigate_the_same_stack_twice() {
    let mut arrow = NavArrow::over(());
    let stack = arrow
        .app
        .world()
        .get::<ChildOf>(arrow.view)
        .unwrap()
        .parent();
    arrow.swiped_back(arrow.view);
    let replacement = arrow.app.world_mut().spawn((Browser, ChildOf(stack))).id();
    arrow
        .app
        .world_mut()
        .entity_mut(stack)
        .insert(vmux_layout::page_slot::Current::new(
            Some(replacement),
            PageMetadata::default(),
        ));
    arrow.swiped_back(replacement);
    assert_eq!(arrow.cef_navigations(), [arrow.view]);
}

#[test]
fn command_invocations_dispatch_to_concrete_requests() {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        vmux_feature::RegistryPlugin,
        FeaturePlugin::new(crate::Feature::MANIFEST),
        CommandRuntimePlugin,
        CommandMessagePlugin {
            registrations: &[
                NavigationRequest::COMMAND_MESSAGE,
                OpenRequest::COMMAND_MESSAGE,
                ZoomRequest::COMMAND_MESSAGE,
                ShowDevToolsRequest::COMMAND_MESSAGE,
            ],
        },
    ))
    .add_message::<NavigationRequest>()
    .add_message::<OpenRequest>()
    .add_message::<ZoomRequest>()
    .add_message::<ShowDevToolsRequest>();
    app.world_mut()
        .resource_mut::<Messages<CommandInvocation>>()
        .write_batch([
            CommandInvocation::new(Entity::PLACEHOLDER, "open_in_place")
                .with_arguments(serde_json::json!({"url": "https://vmux.ai"})),
            CommandInvocation::new(Entity::PLACEHOLDER, "browser_reload"),
        ]);

    app.update();

    let open_requests = app
        .world_mut()
        .resource_mut::<Messages<OpenRequest>>()
        .drain()
        .collect::<Vec<_>>();
    let navigation_requests = app
        .world_mut()
        .resource_mut::<Messages<NavigationRequest>>()
        .drain()
        .collect::<Vec<_>>();
    assert_eq!(
        open_requests,
        [OpenRequest {
            origin: Entity::PLACEHOLDER,
            url: Some("https://vmux.ai".to_string()),
        }]
    );
    assert_eq!(
        navigation_requests,
        [NavigationRequest::focused(NavigationOperation::Reload)]
    );
}

#[test]
fn sidebar_selection_advances_the_entire_restored_ancestry() {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        vmux_ecs::PrimitivesPlugin,
        SideSheetCommandPlugin,
    ));
    let restored = LastActivatedAt(LastActivatedAt::now().0 + 5_000);
    let window = app.world_mut().spawn_empty().id();
    let root = app.world_mut().spawn((HostWindow(window), restored)).id();
    let space = app
        .world_mut()
        .spawn((Space, CurrentSpace, Active, restored, ChildOf(root)))
        .id();
    let tab = app
        .world_mut()
        .spawn((Tab::default(), Active, restored, ChildOf(space)))
        .id();
    let branch = app
        .world_mut()
        .spawn((
            Pane,
            PaneSplit {
                direction: vmux_layout::pane::PaneSplitDirection::Row,
            },
            restored,
            ChildOf(tab),
        ))
        .id();
    let leaf = app
        .world_mut()
        .spawn((Pane, restored, ChildOf(branch)))
        .id();
    let stack = app
        .world_mut()
        .spawn((Stack::bundle(), restored, ChildOf(leaf)))
        .id();
    let view = app.world_mut().spawn(ChildOf(root)).id();
    app.world_mut().trigger(UiEvent {
        page: view,
        payload: SideSheetStackActivateRequest {
            pane_id: leaf.to_bits(),
            stack_id: stack.to_bits(),
        },
    });
    app.update();
    let selected = app.world().get::<LastActivatedAt>(stack).unwrap().0;
    assert!(selected > restored.0);
    for entity in [root, space, tab, branch, leaf] {
        assert_eq!(
            app.world().get::<LastActivatedAt>(entity).unwrap().0,
            selected
        );
    }
}

#[test]
fn header_origin_targets_its_own_window_stack() {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, CommandDispatchPlugin));
    let first_window = app.world_mut().spawn_empty().id();
    let second_window = app.world_mut().spawn_empty().id();
    let first_root = app
        .world_mut()
        .spawn((
            HostWindow(first_window),
            vmux_layout::window::WindowHost(first_window),
        ))
        .id();
    let second_root = app
        .world_mut()
        .spawn((
            HostWindow(second_window),
            vmux_layout::window::WindowHost(second_window),
        ))
        .id();
    let first_space = app
        .world_mut()
        .spawn((
            Space,
            CurrentSpace,
            Active,
            vmux_ecs::EffectiveStartupUrl::default(),
            ChildOf(first_root),
        ))
        .id();
    let second_space = app
        .world_mut()
        .spawn((
            Space,
            CurrentSpace,
            Active,
            vmux_ecs::EffectiveStartupUrl::default(),
            ChildOf(second_root),
        ))
        .id();
    let first_tab = app
        .world_mut()
        .spawn((
            Tab::default(),
            Active,
            LastActivatedAt(1),
            ChildOf(first_space),
        ))
        .id();
    let second_tab = app
        .world_mut()
        .spawn((
            Tab::default(),
            Active,
            LastActivatedAt(1),
            ChildOf(second_space),
        ))
        .id();
    let first_pane = app
        .world_mut()
        .spawn((Pane, LastActivatedAt(1), ChildOf(first_tab)))
        .id();
    let second_pane = app
        .world_mut()
        .spawn((Pane, LastActivatedAt(1), ChildOf(second_tab)))
        .id();
    let first_stack = app
        .world_mut()
        .spawn((
            Stack::bundle(),
            Active,
            LastActivatedAt(1),
            ChildOf(first_pane),
        ))
        .id();
    let second_stack = app
        .world_mut()
        .spawn((
            Stack::bundle(),
            Active,
            LastActivatedAt(1),
            ChildOf(second_pane),
        ))
        .id();
    let second_header = app.world_mut().spawn(ChildOf(second_root)).id();
    app.world_mut().spawn(
        vmux_layout::active_pane::ActiveStack {
            tab: Some(first_tab),
            pane: Some(first_pane),
            stack: Some(first_stack),
        }
        .local_bundle(),
    );
    app.world_mut().write_message(OpenRequest {
        origin: second_header,
        url: Some("vmux://projects/".to_string()),
    });

    app.update();

    let opened = app
        .world_mut()
        .resource_mut::<Messages<PageOpenRequest>>()
        .drain()
        .collect::<Vec<_>>();
    assert_eq!(opened.len(), 1);
    assert!(matches!(
        opened[0].target,
        PageOpenTarget::Stack(stack) if stack == second_stack
    ));
}

#[test]
fn the_back_arrow_walks_host_history_instead_of_asking_chromium() {
    let mut arrow = NavArrow::over_a_hosted_page();

    arrow.pressed_back();

    assert!(
        arrow.walked_back(),
        "the arrow must move the host history cursor off its newest entry"
    );
    assert!(
        arrow.cef_navigations().is_empty(),
        "a hosted page has no Chromium browser to walk back"
    );
}

#[test]
fn the_back_arrow_still_asks_chromium_for_a_page_chromium_renders() {
    let mut arrow = NavArrow::over(());

    arrow.pressed_back();

    assert_eq!(arrow.cef_navigations(), vec![arrow.view]);
}

#[test]
fn the_side_sheet_close_button_names_the_stack_it_sits_on() {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        vmux_layout::LayoutContractPlugin,
        SideSheetCommandPlugin,
    ))
    .add_message::<vmux_layout::stack::OpenRequest>()
    .add_message::<PageOpenRequest>();

    let pane = app.world_mut().spawn(Pane).id();
    let middle = app
        .world_mut()
        .spawn((Stack::bundle(), LastActivatedAt(1), ChildOf(pane)))
        .id();
    let active = app
        .world_mut()
        .spawn((Stack::bundle(), LastActivatedAt(2), ChildOf(pane)))
        .id();
    let mut cursor = app
        .world()
        .resource::<Messages<CloseStackRequest>>()
        .get_cursor();

    app.world_mut()
        .trigger(UiEvent::<SideSheetStackCloseRequest> {
            page: Entity::PLACEHOLDER,
            payload: SideSheetStackCloseRequest {
                pane_id: pane.to_bits(),
                stack_id: middle.to_bits(),
            },
        });
    app.world_mut().flush();

    let requests = app.world().resource::<Messages<CloseStackRequest>>();
    let closed: Vec<Entity> = cursor.read(requests).map(|request| request.stack).collect();
    assert_eq!(
        closed,
        vec![middle],
        "the button closes its own stack, not whichever one is active"
    );
    assert_eq!(
        app.world().get::<LastActivatedAt>(active).unwrap().0,
        2,
        "closing an inactive stack must not disturb activation"
    );
}

#[test]
fn side_sheet_resize_is_live_but_saved_only_when_settled() {
    let mut settings = LayoutSettings::default();
    settings.side_sheet.width = 220.0;
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, SideSheetCommandPlugin))
        .add_message::<vmux_feature::settings::SettingsSaveRequest>();
    app.world_mut().spawn(settings);
    let sheet = app
        .world_mut()
        .spawn((SideSheet, SideSheetPosition::Left, Node::default()))
        .id();
    let mut saves = app
        .world()
        .resource::<Messages<vmux_feature::settings::SettingsSaveRequest>>()
        .get_cursor();

    app.world_mut().trigger(UiEvent::<SideSheetResizeEvent> {
        page: Entity::PLACEHOLDER,
        payload: SideSheetResizeEvent::live(320.0),
    });
    app.world_mut().flush();

    assert_eq!(
        app.world().get::<Node>(sheet).unwrap().width,
        Val::Px(320.0)
    );
    assert_eq!(
        <LayoutSettings as vmux_feature::settings::SettingsSection>::get_in(app.world_mut())
            .unwrap()
            .side_sheet
            .width,
        220.0
    );
    assert_eq!(
        saves
            .read(
                app.world()
                    .resource::<Messages<vmux_feature::settings::SettingsSaveRequest>>(),
            )
            .count(),
        0,
    );

    app.world_mut().trigger(UiEvent::<SideSheetResizeEvent> {
        page: Entity::PLACEHOLDER,
        payload: SideSheetResizeEvent::settled(320.0),
    });
    app.world_mut().flush();

    assert_eq!(
        <LayoutSettings as vmux_feature::settings::SettingsSection>::get_in(app.world_mut())
            .unwrap()
            .side_sheet
            .width,
        320.0
    );
    assert_eq!(
        saves
            .read(
                app.world()
                    .resource::<Messages<vmux_feature::settings::SettingsSaveRequest>>(),
            )
            .count(),
        1,
    );
}

struct SideSheetSpaces {
    app: App,
    pane_in_first_tab: Entity,
    second_tab: Entity,
    tab_in_other_space: Entity,
}

impl SideSheetSpaces {
    fn start() -> Self {
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            vmux_layout::LayoutContractPlugin,
            SideSheetCommandPlugin,
        ))
        .add_message::<vmux_layout::stack::OpenRequest>()
        .add_message::<PageOpenRequest>();

        let space = app
            .world_mut()
            .spawn((Space, SpaceId("work".to_string()), Active))
            .id();
        let first_tab = app.world_mut().spawn((Tab::default(), ChildOf(space))).id();
        let pane_in_first_tab = app.world_mut().spawn((Pane, ChildOf(first_tab))).id();
        app.world_mut()
            .spawn((Stack::bundle(), ChildOf(pane_in_first_tab)));
        let second_tab = app.world_mut().spawn((Tab::default(), ChildOf(space))).id();
        let other_space = app
            .world_mut()
            .spawn((Space, SpaceId("play".to_string())))
            .id();
        let tab_in_other_space = app
            .world_mut()
            .spawn((Tab::default(), ChildOf(other_space)))
            .id();

        Self {
            app,
            pane_in_first_tab,
            second_tab,
            tab_in_other_space,
        }
    }

    fn set(&mut self, section: &str, expanded: bool) {
        self.app
            .world_mut()
            .trigger(UiEvent::<SideSheetSectionRequest> {
                page: Entity::PLACEHOLDER,
                payload: SideSheetSectionRequest {
                    pane_id: self.pane_in_first_tab.to_bits(),
                    path: section.to_string(),
                    expanded,
                },
            });
        self.app.world_mut().flush();
    }

    fn sections_under(&mut self, entity: Entity) -> SideSheetSectionsExpanded {
        self.app
            .world_mut()
            .run_system_once(
                move |spaces: vmux_layout::space::SpaceHierarchy,
                      expanded: Query<&SideSheetSectionsExpanded, With<Space>>| {
                    spaces
                        .get(entity)
                        .and_then(|space| expanded.get(space).ok())
                        .copied()
                        .unwrap_or_default()
                },
            )
            .expect("the reader runs")
    }
}

#[test]
fn files_start_closed_and_stay_expanded_across_pages() {
    let mut spaces = SideSheetSpaces::start();
    let first_pane = spaces.pane_in_first_tab;
    assert!(!spaces.sections_under(first_pane).projects);
    spaces.set("projects", true);

    let second_tab = spaces.second_tab;
    assert!(
        spaces.sections_under(second_tab).projects,
        "a card is expanded for the whole space, so switching tab must not fold it"
    );
}

#[test]
fn expanding_a_card_leaves_the_other_spaces_alone() {
    let mut spaces = SideSheetSpaces::start();
    spaces.set("projects", true);

    let elsewhere = spaces.tab_in_other_space;
    assert!(!spaces.sections_under(elsewhere).projects);
}

#[test]
fn bookmarks_start_open_and_keep_the_closed_choice_across_tabs() {
    let mut spaces = SideSheetSpaces::start();
    let first_pane = spaces.pane_in_first_tab;
    assert!(spaces.sections_under(first_pane).bookmarks);
    spaces.set("bookmarks", false);
    let second_tab = spaces.second_tab;
    assert!(!spaces.sections_under(second_tab).bookmarks);
    let elsewhere = spaces.tab_in_other_space;
    assert!(spaces.sections_under(elsewhere).bookmarks);
    spaces.set("bookmarks", true);
    assert!(spaces.sections_under(second_tab).bookmarks);
}
