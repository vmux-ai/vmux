use crate::Browser;
use crate::host::AgentBrowserNavigate;
use crate::host::PendingNavigationSnapshot;
use crate::input::RecentBrowserInteraction;
use bevy::ecs::relationship::Relationship;
use bevy::ecs::system::Commands;
use bevy::prelude::*;
use vmux_api::protocol::{AgentRequest, AgentRequestId};
use vmux_ecs::agent::{AgentRequestInput, CommandOrigin};
use vmux_ecs::{
    LastActivatedAt, PageMetadata, PageOpenDeferred, PageOpenError, PageOpenHandled, PageOpenId,
    PageOpenSet, PageOpenTask,
};
use vmux_flex::prelude::Visibility;
use vmux_layout::active_pane::ActiveStack;
use vmux_layout::pane::Pane;
use vmux_layout::settings::{
    FocusRingSettings, LayoutSettings, PaneSettings, SideSheetSettings, WindowSettings,
};
use vmux_setting::{AppSettings, BrowserSettings, ShortcutSettings};
use vmux_terminal::Terminal;

use bevy_cef::prelude::RequestNavigate;

fn test_settings() -> AppSettings {
    AppSettings {
        browser: BrowserSettings {
            startup_url: "about:blank".to_string(),
            ..Default::default()
        },
        layout: LayoutSettings {
            radius: 0.0,
            window: WindowSettings { padding: 0.0 },
            pane: PaneSettings::default(),
            side_sheet: SideSheetSettings::default(),
            focus_ring: FocusRingSettings::default(),
        },
        shortcuts: ShortcutSettings::default(),
        terminal: None,
        auto_update: false,
        update_channel: Default::default(),
        agent: vmux_setting::AgentSettings::default(),
        spaces: Default::default(),
        projects: Default::default(),
        recording: Default::default(),
        editor: Default::default(),
        appearance: Default::default(),
    }
}

fn set_focus(app: &mut App, pane: Option<Entity>, stack: Option<Entity>) {
    let focus = ActiveStack {
        pane,
        stack,
        ..default()
    };
    let world = app.world_mut();
    let mut query = world.query::<&mut ActiveStack>();
    if let Ok(mut current) = query.single_mut(world) {
        *current = focus;
    } else {
        world.spawn(focus.local_bundle());
    }
}

struct ConsumerPlugin;

impl Plugin for ConsumerPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            vmux_layout::LayoutContractPlugin,
            vmux_terminal::TerminalRequestPlugin,
            crate::page::PagePlugin,
            crate::navigation::NavigationPlugin,
            crate::host::AgentBrowserPlugin,
        ))
        .insert_resource(bevy_cef::prelude::WebviewCommittedNavigationReceiver(
            async_channel::unbounded().1,
        ))
        .add_message::<vmux_space::SpaceAttachRequest>()
        .add_message::<vmux_space::SpaceCreateRequest>()
        .add_message::<vmux_space::SpaceDeleteRequest>()
        .add_message::<vmux_space::SpaceOpenPageRequest>()
        .add_message::<vmux_space::SpaceRenameRequest>()
        .add_message::<vmux_history::HistoryOpenIntent>()
        .add_message::<vmux_ecs::page::HostHistoryStep>()
        .add_message::<bevy_cef::core::prelude::WebviewCommittedNavigationEvent>()
        .add_systems(
            Update,
            handle_test_known_page_open.in_set(PageOpenSet::HandleKnownPages),
        );
    }
}

type PendingPageOpen = (Without<PageOpenHandled>, Without<PageOpenError>);

fn handle_test_known_page_open(
    tasks: Query<(Entity, &PageOpenTask), PendingPageOpen>,
    navigations: Query<&vmux_ecs::PageNavigation>,
    time: Res<Time>,
    mut commands: Commands,
) {
    for (entity, task) in &tasks {
        if !navigations
            .get(task.stack)
            .is_ok_and(|navigation| vmux_ecs::PageNavigationOps(*navigation).matches(task.id))
        {
            continue;
        }
        if task.url.starts_with("vmux://terminal/") {
            commands.entity(task.stack).despawn_children();
            commands.spawn((
                Browser,
                Terminal,
                vmux_layout::hosted_page::SurfaceHandoff::new(
                    Vec::new(),
                    task.id,
                    0,
                    time.elapsed(),
                ),
                Visibility::Hidden,
                ChildOf(task.stack),
            ));
            commands.entity(entity).insert(PageOpenHandled);
        } else if task.url.starts_with("vmux://sessions/") {
            commands.entity(task.stack).despawn_children();
            commands.entity(entity).insert(PageOpenHandled);
        }
    }
}

#[derive(Resource, Default)]
struct CapturedNavigateUrls(Vec<String>);

#[test]
fn browser_navigate_routes_the_url_through_page_open() {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, vmux_command::CommandPlugin, ConsumerPlugin));
    app.insert_resource(test_settings())
        .init_resource::<CapturedNavigateUrls>();

    let pane = app.world_mut().spawn(Pane).id();
    let stack = app
        .world_mut()
        .spawn(vmux_layout::stack::Stack::bundle())
        .insert(ChildOf(pane))
        .id();
    let view = app.world_mut().spawn(Browser).insert(ChildOf(stack)).id();
    app.world_mut()
        .entity_mut(stack)
        .insert(vmux_layout::page_slot::Current::new(
            Some(view),
            PageMetadata::default(),
        ));

    set_focus(&mut app, Some(pane), Some(stack));

    app.add_observer(
        |trigger: On<RequestNavigate>, mut captured: ResMut<CapturedNavigateUrls>| {
            captured.0.push(trigger.url.clone());
        },
    );

    app.world_mut()
        .resource_mut::<Messages<AgentRequestInput>>()
        .write(AgentRequestInput {
            request_id: AgentRequestId::new(),
            origin: CommandOrigin::User,
            request: AgentRequest::encode(&AgentBrowserNavigate {
                url: "https://example.com".to_string(),
                pane: None,
            })
            .unwrap(),
        });

    app.update();
    app.update();

    let captured = app.world().resource::<CapturedNavigateUrls>();
    assert!(captured.0.is_empty());
    assert_eq!(
        app.world().get::<PageMetadata>(stack).unwrap().url,
        "https://example.com"
    );
}

#[test]
fn browser_navigate_auto_spawns_tab_when_pane_is_empty() {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, vmux_command::CommandPlugin, ConsumerPlugin));
    app.insert_resource(test_settings());

    let pane = app.world_mut().spawn(Pane).id();

    set_focus(&mut app, Some(pane), None);

    app.world_mut()
        .resource_mut::<Messages<AgentRequestInput>>()
        .write(AgentRequestInput {
            request_id: AgentRequestId::new(),
            origin: CommandOrigin::User,
            request: AgentRequest::encode(&AgentBrowserNavigate {
                url: "https://example.com".to_string(),
                pane: None,
            })
            .unwrap(),
        });

    app.update();
    app.update();

    let world = app.world_mut();
    let mut tabs = world.query_filtered::<&ChildOf, With<vmux_layout::stack::Stack>>();
    let tab_count_under_pane = tabs
        .iter(world)
        .filter(|child_of| child_of.get() == pane)
        .count();
    assert_eq!(
        tab_count_under_pane, 1,
        "browser_navigate should have spawned exactly one tab in the focused pane"
    );

    let mut tab_metadata = world.query_filtered::<&PageMetadata, With<vmux_layout::stack::Stack>>();
    let tab_urls: Vec<String> = tab_metadata.iter(world).map(|p| p.url.clone()).collect();
    assert!(
        tab_urls.contains(&"https://example.com".to_string()),
        "tab entity should have PageMetadata with the URL; found {tab_urls:?}"
    );

    let mut browsers = world.query::<(&Browser, &PageMetadata)>();
    let urls: Vec<String> = browsers.iter(world).map(|(_, p)| p.url.clone()).collect();
    assert!(
        urls.contains(&"https://example.com".to_string()),
        "browser entity with the URL should exist; found {urls:?}"
    );
}

#[test]
fn agent_browser_navigate_stacks_new_page_and_waits_for_snapshot() {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, ConsumerPlugin));
    app.insert_resource(test_settings());

    let pane = app.world_mut().spawn(Pane).id();
    let first_stack = app
        .world_mut()
        .spawn((
            vmux_layout::stack::Stack::bundle(),
            LastActivatedAt(1),
            ChildOf(pane),
        ))
        .id();
    app.world_mut().spawn((Browser, ChildOf(first_stack)));
    let request_id = [7; 16];
    app.world_mut()
        .resource_mut::<Messages<vmux_layout::BrowserNavigateRequest>>()
        .write(vmux_layout::BrowserNavigateRequest {
            url: "https://second.example".into(),
            pane: Some(pane.to_bits().to_string()),
            request_id: Some(request_id),
            new_stack: true,
            profile: Some("agent-1".into()),
        });

    app.update();
    app.update();

    let world = app.world_mut();
    let mut stacks = world.query_filtered::<
            (Entity, &PageMetadata, &LastActivatedAt),
            With<vmux_layout::stack::Stack>,
        >();
    let second = stacks
        .iter(world)
        .find(|(_, metadata, _)| metadata.url == "https://second.example")
        .map(|(entity, _, activated)| (entity, activated.0))
        .expect("new browser stack");
    assert_ne!(second.0, first_stack);
    assert!(second.1 > 1);
    let mut pending = world.query::<&PendingNavigationSnapshot>();
    let pending = pending.iter(world).collect::<Vec<_>>();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].request_id, request_id);
}

#[test]
fn agent_browser_navigate_does_not_raise_new_stack_during_user_interaction() {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, ConsumerPlugin));
    app.insert_resource(test_settings());

    let pane = app.world_mut().spawn(Pane).id();
    let first_stack = app
        .world_mut()
        .spawn((
            vmux_layout::stack::Stack::bundle(),
            LastActivatedAt(10),
            ChildOf(pane),
        ))
        .id();
    app.world_mut().spawn((Browser, ChildOf(first_stack)));
    app.world_mut()
        .entity_mut(first_stack)
        .insert(RecentBrowserInteraction::now());
    app.world_mut()
        .resource_mut::<Messages<vmux_layout::BrowserNavigateRequest>>()
        .write(vmux_layout::BrowserNavigateRequest {
            url: "https://second.example".into(),
            pane: Some(pane.to_bits().to_string()),
            request_id: None,
            new_stack: true,
            profile: Some("agent-1".into()),
        });

    app.update();
    app.update();

    let world = app.world_mut();
    let mut stacks = world
        .query_filtered::<(&PageMetadata, &LastActivatedAt), With<vmux_layout::stack::Stack>>();
    let activated = stacks
        .iter(world)
        .find(|(metadata, _)| metadata.url == "https://second.example")
        .map(|(_, activated)| activated.0)
        .expect("new browser stack");
    assert_eq!(activated, 0);
}

#[test]
fn browser_navigate_targets_specific_pane_when_id_provided() {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, vmux_command::CommandPlugin, ConsumerPlugin));
    app.insert_resource(test_settings());

    let pane_a = app.world_mut().spawn(Pane).id();
    let pane_b = app.world_mut().spawn(Pane).id();

    set_focus(&mut app, Some(pane_a), None);

    app.world_mut()
        .resource_mut::<Messages<AgentRequestInput>>()
        .write(AgentRequestInput {
            request_id: AgentRequestId::new(),
            origin: CommandOrigin::User,
            request: AgentRequest::encode(&AgentBrowserNavigate {
                url: "https://example.com".to_string(),
                pane: Some(pane_b.to_bits().to_string()),
            })
            .unwrap(),
        });

    app.update();
    app.update();

    let world = app.world_mut();
    let mut tabs = world.query_filtered::<&ChildOf, With<vmux_layout::stack::Stack>>();
    let tabs_in_b = tabs
        .iter(world)
        .filter(|child_of| child_of.get() == pane_b)
        .count();
    let tabs_in_a = tabs
        .iter(world)
        .filter(|child_of| child_of.get() == pane_a)
        .count();
    assert_eq!(tabs_in_b, 1, "tab should be spawned in target pane B");
    assert_eq!(tabs_in_a, 0, "no tab should be spawned in focused pane A");
}

#[test]
fn browser_navigate_with_terminal_url_spawns_terminal_in_focused_pane() {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, vmux_command::CommandPlugin, ConsumerPlugin));
    app.insert_resource(test_settings());

    let pane = app.world_mut().spawn(Pane).id();
    set_focus(&mut app, Some(pane), None);
    let request_id = AgentRequestId::new();

    app.world_mut()
        .resource_mut::<Messages<AgentRequestInput>>()
        .write(AgentRequestInput {
            request_id,
            origin: CommandOrigin::User,
            request: AgentRequest::encode(&AgentBrowserNavigate {
                url: "vmux://terminal/".to_string(),
                pane: None,
            })
            .unwrap(),
        });

    app.update();
    app.update();

    let world = app.world_mut();
    let terminal_count = world.query::<&Terminal>().iter(world).count();
    assert!(
        terminal_count >= 1,
        "terminal should be spawned in focused pane"
    );
    let mut pending = world.query::<&PendingNavigationSnapshot>();
    assert!(
        pending
            .iter(world)
            .any(|pending| pending.request_id == request_id.0),
        "terminal navigation should wait for its snapshot"
    );
}

#[test]
fn browser_navigate_replaces_the_start_page_stack() {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, ConsumerPlugin));
    app.insert_resource(test_settings());

    let pane = app.world_mut().spawn(Pane).id();
    let stack = app
        .world_mut()
        .spawn((
            vmux_layout::stack::Stack::bundle(),
            LastActivatedAt(1),
            ChildOf(pane),
        ))
        .insert(PageMetadata {
            title: "Start".into(),
            url: "vmux://start/".into(),
            ..default()
        })
        .id();
    app.world_mut().spawn((Browser, ChildOf(stack)));
    set_focus(&mut app, Some(pane), Some(stack));
    app.world_mut()
        .resource_mut::<Messages<vmux_layout::BrowserNavigateRequest>>()
        .write(vmux_layout::BrowserNavigateRequest {
            url: "vmux://terminal/".into(),
            pane: None,
            request_id: None,
            new_stack: false,
            profile: None,
        });

    app.update();
    app.update();

    let world = app.world_mut();
    let stacks = world
        .query_filtered::<Entity, With<vmux_layout::stack::Stack>>()
        .iter(world)
        .collect::<Vec<_>>();
    assert_eq!(stacks, vec![stack]);
    assert_eq!(
        world
            .query::<&ChildOf>()
            .iter(world)
            .filter(|child| child.get() == stack)
            .count(),
        1
    );
}

#[test]
fn browser_navigate_replaces_the_start_page_stack_with_a_web_page() {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, ConsumerPlugin));
    app.insert_resource(test_settings())
        .init_resource::<CapturedNavigateUrls>()
        .add_observer(
            |trigger: On<RequestNavigate>, mut captured: ResMut<CapturedNavigateUrls>| {
                captured.0.push(trigger.url.clone());
            },
        );

    let pane = app.world_mut().spawn(Pane).id();
    let stack = app
        .world_mut()
        .spawn((
            vmux_layout::stack::Stack::bundle(),
            LastActivatedAt(1),
            ChildOf(pane),
        ))
        .insert(PageMetadata {
            title: "Start".into(),
            url: "vmux://start/".into(),
            ..default()
        })
        .id();
    app.world_mut().spawn((Browser, ChildOf(stack)));
    set_focus(&mut app, Some(pane), Some(stack));
    app.world_mut()
        .resource_mut::<Messages<vmux_layout::BrowserNavigateRequest>>()
        .write(vmux_layout::BrowserNavigateRequest {
            url: "https://example.com".into(),
            pane: None,
            request_id: None,
            new_stack: false,
            profile: None,
        });

    app.update();
    app.update();

    let world = app.world_mut();
    assert_eq!(
        world
            .query_filtered::<Entity, With<vmux_layout::stack::Stack>>()
            .iter(world)
            .count(),
        1
    );
    assert!(world.resource::<CapturedNavigateUrls>().0.is_empty());
}

#[test]
fn browser_navigate_keeps_the_start_page_for_an_explicit_new_stack() {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, ConsumerPlugin));
    app.insert_resource(test_settings());

    let pane = app.world_mut().spawn(Pane).id();
    let stack = app
        .world_mut()
        .spawn((
            vmux_layout::stack::Stack::bundle(),
            LastActivatedAt(1),
            ChildOf(pane),
        ))
        .insert(PageMetadata {
            title: "Start".into(),
            url: "vmux://start/".into(),
            ..default()
        })
        .id();
    app.world_mut().spawn((Browser, ChildOf(stack)));
    set_focus(&mut app, Some(pane), Some(stack));
    app.world_mut()
        .resource_mut::<Messages<vmux_layout::BrowserNavigateRequest>>()
        .write(vmux_layout::BrowserNavigateRequest {
            url: "vmux://terminal/".into(),
            pane: None,
            request_id: None,
            new_stack: true,
            profile: None,
        });

    app.update();
    app.update();

    let world = app.world_mut();
    assert_eq!(
        world
            .query_filtered::<Entity, With<vmux_layout::stack::Stack>>()
            .iter(world)
            .count(),
        2
    );
}

#[test]
fn browser_navigate_with_terminal_url_and_target_pane_uses_target() {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, vmux_command::CommandPlugin, ConsumerPlugin));
    app.insert_resource(test_settings());

    let pane_a = app.world_mut().spawn(Pane).id();
    let pane_b = app.world_mut().spawn(Pane).id();
    set_focus(&mut app, Some(pane_a), None);

    app.world_mut()
        .resource_mut::<Messages<AgentRequestInput>>()
        .write(AgentRequestInput {
            request_id: AgentRequestId::new(),
            origin: CommandOrigin::User,
            request: AgentRequest::encode(&AgentBrowserNavigate {
                url: "vmux://terminal/".to_string(),
                pane: Some(pane_b.to_bits().to_string()),
            })
            .unwrap(),
        });

    app.update();
    app.update();

    let world = app.world_mut();
    let mut terminals = world.query_filtered::<&ChildOf, With<Terminal>>();
    let term_parents: Vec<Entity> = terminals.iter(world).map(|c| c.get()).collect();
    let mut found_in_b = 0;
    let mut found_in_a = 0;
    for tab in &term_parents {
        if let Some(co) = world.get::<ChildOf>(*tab) {
            if co.get() == pane_b {
                found_in_b += 1;
            } else if co.get() == pane_a {
                found_in_a += 1;
            }
        }
    }
    assert_eq!(found_in_b, 1, "terminal should be in target pane B");
    assert_eq!(found_in_a, 0, "no terminal in focused pane A");
}

#[test]
fn browser_navigate_with_unknown_vmux_url_errors() {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, vmux_command::CommandPlugin, ConsumerPlugin));
    app.insert_resource(test_settings());

    let pane = app.world_mut().spawn(Pane).id();
    set_focus(&mut app, Some(pane), None);

    app.world_mut()
        .resource_mut::<Messages<AgentRequestInput>>()
        .write(AgentRequestInput {
            request_id: AgentRequestId::new(),
            origin: CommandOrigin::User,
            request: AgentRequest::encode(&AgentBrowserNavigate {
                url: "vmux://nonsense/".to_string(),
                pane: None,
            })
            .unwrap(),
        });

    app.update();
    app.update();
    app.update();

    let world = app.world_mut();
    let mut browsers = world.query_filtered::<&PageMetadata, With<Browser>>();
    let browser_titles: Vec<String> = browsers
        .iter(world)
        .map(|meta| meta.title.clone())
        .collect();
    let terminal_count = world.query::<&Terminal>().iter(world).count();
    assert_eq!(
        browser_titles,
        vec!["Page not found".to_string()],
        "unknown vmux URL should render an error page"
    );
    assert_eq!(
        terminal_count, 0,
        "no terminal should be spawned for unknown vmux URL"
    );
}

#[test]
fn deferred_page_open_is_not_claimed_by_fallback() {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .add_plugins(crate::page::PagePlugin);
    let stack = app.world_mut().spawn_empty().id();
    let task = app
        .world_mut()
        .spawn((
            PageOpenTask {
                id: PageOpenId::new(),
                stack,
                url: "vmux://sessions/claude".to_string(),
                request_id: None,
            },
            PageOpenDeferred,
        ))
        .id();

    app.update();
    app.update();

    assert!(app.world().get::<PageOpenHandled>(task).is_none());
    assert!(app.world().get::<PageOpenError>(task).is_none());
}

#[test]
fn page_open_error_renders_error_page() {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, vmux_command::CommandPlugin, ConsumerPlugin));
    app.insert_resource(test_settings());

    let pane = app.world_mut().spawn(Pane).id();
    let stack = app
        .world_mut()
        .spawn((
            vmux_layout::stack::Stack::bundle(),
            vmux_history::LastActivatedAt::now(),
            ChildOf(pane),
        ))
        .id();

    let navigation = PageOpenId::new();
    app.world_mut()
        .entity_mut(stack)
        .insert(vmux_ecs::PageNavigation::new(navigation));
    app.world_mut().spawn((
        PageOpenTask {
            id: navigation,
            stack,
            url: "vmux://terminal/bad".to_string(),
            request_id: None,
        },
        PageOpenError {
            message: "malformed terminal URL".to_string(),
        },
    ));

    app.update();
    app.update();

    let world = app.world_mut();
    let mut browsers = world.query_filtered::<&PageMetadata, With<Browser>>();
    let browser_titles: Vec<String> = browsers
        .iter(world)
        .map(|meta| meta.title.clone())
        .collect();
    assert_eq!(
        browser_titles,
        vec!["Page failed to load".to_string()],
        "page handler errors should render an error page"
    );
}

#[test]
fn browser_navigate_with_claude_url_does_not_spawn_standalone_browser() {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, vmux_command::CommandPlugin, ConsumerPlugin));
    app.insert_resource(test_settings());

    let pane = app.world_mut().spawn(Pane).id();
    set_focus(&mut app, Some(pane), None);

    app.world_mut()
        .resource_mut::<Messages<AgentRequestInput>>()
        .write(AgentRequestInput {
            request_id: AgentRequestId::new(),
            origin: CommandOrigin::User,
            request: AgentRequest::encode(&AgentBrowserNavigate {
                url: "vmux://sessions/claude/cli/".into(),
                pane: None,
            })
            .unwrap(),
        });

    app.update();
    app.update();

    let world = app.world_mut();
    let standalone_browser_count = world
        .query_filtered::<&Browser, Without<Terminal>>()
        .iter(world)
        .count();
    assert_eq!(
        standalone_browser_count, 0,
        "claude URL should never spawn a standalone browser tab"
    );
}

#[test]
fn browser_navigate_with_codex_url_does_not_spawn_standalone_browser() {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, vmux_command::CommandPlugin, ConsumerPlugin));
    app.insert_resource(test_settings());

    let pane = app.world_mut().spawn(Pane).id();
    set_focus(&mut app, Some(pane), None);

    app.world_mut()
        .resource_mut::<Messages<AgentRequestInput>>()
        .write(AgentRequestInput {
            request_id: AgentRequestId::new(),
            origin: CommandOrigin::User,
            request: AgentRequest::encode(&AgentBrowserNavigate {
                url: "vmux://sessions/codex/cli/".into(),
                pane: None,
            })
            .unwrap(),
        });

    app.update();
    app.update();

    let world = app.world_mut();
    let standalone_browser_count = world
        .query_filtered::<&Browser, Without<Terminal>>()
        .iter(world)
        .count();
    assert_eq!(
        standalone_browser_count, 0,
        "codex URL should never spawn a standalone browser tab"
    );
}
