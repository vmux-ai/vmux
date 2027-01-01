use std::time::{Duration, Instant};
use vmux_manifest::manifest::FeatureManifest;

use vmux_api::protocol::AgentCommandTool;
use vmux_cef::prelude::*;
use vmux_contract::layout::pane::Pane;
use vmux_contract::layout::space::{CurrentSpace, Space};
use vmux_contract::layout::stack::{ActiveStack, LocalActiveStackBundle, StackBundle};
use vmux_contract::layout::surface::{Browser, Current};
use vmux_contract::layout::tab::Tab;
use vmux_contract::layout::window::WindowHost;
use vmux_contract::team::User;
use vmux_ecs::LastActivatedAt;
use vmux_ecs::page::{HostHistory, HostHistoryObserve, PagePlugin};
use vmux_ecs::{Active, PageMetadata, PageOpenRequest, PageOpenTarget};
use vmux_manifest::command::{
    CommandDefinition, CommandInvocation, CommandMessagePlugin, CommandRuntimePlugin,
};

use super::dispatch::{CommandDispatchPlugin, HistoryGestureCooldown};
use super::*;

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
    let user = fixture.app.world_mut().spawn(User).id();
    for id in ["browser_reload", "browser_hard_reload"] {
        fixture
            .app
            .world_mut()
            .write_message(CommandInvocation::from((user, id)));
        fixture.app.update();
        fixture.app.update();
    }
    let unrelated = fixture.app.world_mut().spawn_empty().id();
    fixture
        .app
        .world_mut()
        .write_message(CommandInvocation::from((unrelated, "browser_reload")));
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
    let manifest: &'static FeatureManifest = crate::Feature::MANIFEST.into();
    let mut definitions = manifest
        .commands
        .iter()
        .cloned()
        .map(CommandDefinition::from)
        .collect::<Vec<_>>();
    definitions.retain(|definition| definition.id != "browser_open_history");
    let tools = definitions
        .iter()
        .filter_map(|definition| AgentCommandTool::try_from(definition).ok())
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
        let invocation = CommandInvocation {
            caller: Entity::PLACEHOLDER,
            id: tool.name,
            arguments: vmux_ecs::JsonArguments(arguments),
        };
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
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            vmux_ecs::UiIpcPlugin,
            CommandRuntimePlugin,
            vmux_ecs::PrimitivesPlugin,
            PagePlugin,
            CommandPlugin,
        ))
        .add_message::<PageOpenRequest>()
        .init_resource::<CefNavigations>()
        .add_observer(CefNavigations::record_back);

        let tab = app
            .world_mut()
            .spawn((
                Tab::default(),
                LastActivatedAt(vmux_ecs::UnixMillis::now().0),
            ))
            .id();
        let pane = app
            .world_mut()
            .spawn((
                Pane,
                LastActivatedAt(vmux_ecs::UnixMillis::now().0),
                ChildOf(tab),
            ))
            .id();
        let stack = app
            .world_mut()
            .spawn((
                StackBundle::default(),
                LastActivatedAt(vmux_ecs::UnixMillis::now().0),
                ChildOf(pane),
            ))
            .id();
        let view = app.world_mut().spawn((Browser, ChildOf(stack), page)).id();
        app.world_mut().entity_mut(stack).insert(Current {
            surface: Some(view),
            metadata: PageMetadata::default(),
        });
        app.world_mut()
            .spawn(LocalActiveStackBundle::from(ActiveStack {
                tab: Some(tab),
                pane: Some(pane),
                stack: Some(stack),
            }));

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
        self.app.world_mut().write_message(CommandInvocation::from((
            Entity::PLACEHOLDER,
            "browser_prev_page",
        )));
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
            .spawn((
                Pane,
                LastActivatedAt(vmux_ecs::UnixMillis::now().0),
                ChildOf(tab),
            ))
            .id();
        let other_stack = self
            .app
            .world_mut()
            .spawn((
                StackBundle::default(),
                LastActivatedAt(vmux_ecs::UnixMillis::now().0),
                ChildOf(other_pane),
            ))
            .id();
        let view = self
            .app
            .world_mut()
            .spawn((Browser, HostHistory::default(), ChildOf(other_stack)))
            .id();
        self.app
            .world_mut()
            .entity_mut(other_stack)
            .insert(Current {
                surface: Some(view),
                metadata: PageMetadata::default(),
            });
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
            .write_message(NavigationRequest::from((view, NavigationOperation::Back)));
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
            .write_message(NavigationRequest::from((arrow.view, operation)));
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
            .write_message(NavigationRequest::from((view, NavigationOperation::Back)));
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
        .write_message(CommandInvocation::from((
            Entity::PLACEHOLDER,
            "browser_next_page",
        )));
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
        .0 = Some(Instant::now() - Duration::from_millis(650));
    arrow
        .app
        .world_mut()
        .write_message(NavigationRequest::from((
            arrow.view,
            NavigationOperation::Forward,
        )));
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
    arrow.app.world_mut().entity_mut(stack).insert(Current {
        surface: Some(current),
        metadata: PageMetadata::default(),
    });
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
    arrow.app.world_mut().entity_mut(stack).insert(Current {
        surface: Some(replacement),
        metadata: PageMetadata::default(),
    });
    arrow.swiped_back(replacement);
    assert_eq!(arrow.cef_navigations(), [arrow.view]);
}

#[test]
fn command_invocations_dispatch_to_concrete_requests() {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        vmux_manifest::RegistryPlugin,
        ManifestPlugin::new(crate::Feature::MANIFEST),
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
            CommandInvocation {
                caller: Entity::PLACEHOLDER,
                id: "open_in_place".into(),
                arguments: vmux_ecs::JsonArguments(serde_json::json!({"url": "https://vmux.ai"})),
            },
            CommandInvocation::from((Entity::PLACEHOLDER, "browser_reload")),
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
fn header_origin_targets_its_own_window_stack() {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        CommandDispatchPlugin,
    ));
    let first_window = app.world_mut().spawn_empty().id();
    let second_window = app.world_mut().spawn_empty().id();
    let first_root = app
        .world_mut()
        .spawn((HostWindow(first_window), WindowHost(first_window)))
        .id();
    let second_root = app
        .world_mut()
        .spawn((HostWindow(second_window), WindowHost(second_window)))
        .id();
    let first_space = app
        .world_mut()
        .spawn((
            Space,
            CurrentSpace,
            Active,
            vmux_contract::EffectiveStartupUrl::default(),
            ChildOf(first_root),
        ))
        .id();
    let second_space = app
        .world_mut()
        .spawn((
            Space,
            CurrentSpace,
            Active,
            vmux_contract::EffectiveStartupUrl::default(),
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
            StackBundle::default(),
            Active,
            LastActivatedAt(1),
            ChildOf(first_pane),
        ))
        .id();
    let second_stack = app
        .world_mut()
        .spawn((
            StackBundle::default(),
            Active,
            LastActivatedAt(1),
            ChildOf(second_pane),
        ))
        .id();
    let second_header = app.world_mut().spawn(ChildOf(second_root)).id();
    app.world_mut()
        .spawn(LocalActiveStackBundle::from(ActiveStack {
            tab: Some(first_tab),
            pane: Some(first_pane),
            stack: Some(first_stack),
        }));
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
