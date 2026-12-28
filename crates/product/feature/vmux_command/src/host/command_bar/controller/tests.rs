use super::*;
use crate::host::snapshot::{
    CommandBarContextSnapshot, CommandBarPagesSnapshot, CommandBarProjectRoots,
    CommandBarWorkSnapshot,
};
use crate::{
    CommandBarContribution, CommandBarContributionFilter, CommandBarOpenProjection,
    CommandDefinition, CommandInvocation, CommandPlugin, LocalizedCommandName,
    ProjectedCommandBarOpen, ReadCommandRequests,
};
use bevy_ecs::schedule::{NodeId, Schedules, SystemSet};
use bevy_ecs::system::RunSystemOnce;
use vmux_api::command_bar::{CommandBarOpenEvent, CommandBarUiState, CommandBarUiStatePatch};
use vmux_api::open_target::OpenTarget;
use vmux_cef::prelude::BinIpcEventRawChannel;
use vmux_contract::launcher::HostsLauncher;
use vmux_contract::overlay::OverlayState;
use vmux_ecs::page::HostsPage;
use vmux_ecs::{PageMetadata, UiStateWrite};
use vmux_ui::i18n::Locale;

#[test]
fn command_bar_mcp_definitions_are_the_dispatchable_command_set() {
    let definitions = (crate::Feature::MANIFEST.manifest())
        .commands
        .iter()
        .cloned()
        .map(vmux_command::CommandDefinition::from)
        .collect::<Vec<_>>();
    let tools = definitions
        .iter()
        .filter_map(|definition| vmux_api::protocol::AgentCommandTool::try_from(definition).ok())
        .filter(|tool| {
            let invocation = CommandInvocation::new(Entity::PLACEHOLDER, &tool.name);
            CommandBarToggleRequest::try_from(&invocation).is_ok()
                || CommandBarEditPageRequest::try_from(&invocation).is_ok()
                || CommandBarPathRequest::try_from(&invocation).is_ok()
                || CommandBarCommandsRequest::try_from(&invocation).is_ok()
        })
        .collect::<Vec<_>>();
    assert_eq!(
        tools
            .iter()
            .map(|tool| tool.name.as_str())
            .collect::<Vec<_>>(),
        [
            "command_bar_open",
            "command_bar_edit_page",
            "command_bar_open_path",
            "command_bar_open_commands",
        ],
    );
    for tool in tools {
        let invocation = CommandInvocation::new(Entity::PLACEHOLDER, tool.name);
        match invocation.id.as_str() {
            "command_bar_open" => {
                assert!(CommandBarToggleRequest::try_from(&invocation).is_ok());
            }
            "command_bar_edit_page" => {
                assert!(CommandBarEditPageRequest::try_from(&invocation).is_ok());
            }
            "command_bar_open_path" => {
                assert!(CommandBarPathRequest::try_from(&invocation).is_ok());
            }
            "command_bar_open_commands" => {
                assert!(CommandBarCommandsRequest::try_from(&invocation).is_ok());
            }
            _ => unreachable!(),
        }
    }
}

#[test]
fn build_payload_includes_commands_and_target() {
    let mut world = World::new();
    world.spawn(CommandDefinition {
        id: "test_command".to_string(),
        aliases: Vec::new(),
        label: "Test Command".to_string(),
        group: "Test".to_string(),
        group_message_ids: Vec::new(),
        accelerator: None,
        hidden: false,
        native_menu: false,
        shortcut_label: None,
        shortcuts: Vec::new(),
        toolbar: None,
        mcp: None,
    });
    let payload = world
        .run_system_once(
            |contributions: Query<CommandBarContribution, CommandBarContributionFilter>| {
                ProjectedCommandBarOpen::from((
                    &contributions,
                    CommandBarOpenProjection {
                        open_id: OpenId(7),
                        native_windowed: false,
                        context: Default::default(),
                        url: String::new(),
                        pages: Default::default(),
                        projects: Default::default(),
                        work: Default::default(),
                        locale: Locale::from("en-US"),
                        tabs: Vec::new(),
                        target: Some(OpenTarget::InPlace),
                    },
                ))
                .0
            },
        )
        .expect("payload system runs");
    assert_eq!(payload.open_id, OpenId(7));
    assert_eq!(payload.target, Some(OpenTarget::InPlace));
    assert!(!payload.commands.is_empty());
}

#[test]
fn command_names_localize_every_hierarchy_segment() {
    let browser = CommandDefinition::new("browser_prev_page", "Back", "Browser > Navigation");
    let pane = CommandDefinition::new("close_pane", "Close Pane", "Layout > Pane");
    assert_eq!(
        LocalizedCommandName::from((&browser, "ja")).0,
        "ブラウザ > ナビゲーション > 戻る"
    );
    assert_eq!(
        LocalizedCommandName::from((&pane, "ja")).0,
        "レイアウト > ペイン > ペインを閉じる"
    );
}

struct RevealFixture;

impl RevealFixture {
    fn waiting(frames: u8, open_id: OpenId) -> PendingCommandBarReveal {
        PendingCommandBarReveal {
            frames,
            open_id,
            payload: Some(CommandBarOpenEvent {
                open_id,
                ..Default::default()
            }),
            started_at: Some(Instant::now()),
            last_retry: None,
        }
    }

    fn reveal_app() -> App {
        let mut app = App::new();
        app.add_plugins(bevy_app::TaskPoolPlugin::default())
            .add_systems(Update, reveal);
        app
    }

    fn size_event() -> vmux_api::command_bar::CommandBarSizeEvent {
        vmux_api::command_bar::CommandBarSizeEvent {
            width: 500,
            height: 300,
            shell_left: 0,
            shell_top: 0,
            shell_width: 500,
            shell_height: 300,
        }
    }
}

#[test]
fn command_bar_open_payload_retries_until_rendered_ack() {
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        vmux_ecs::UiIpcPlugin,
        surface::SurfacePlugin,
    ))
    .insert_non_send(Browsers::default())
    .insert_resource(EmittedToPage::default())
    .add_observer(EmittedToPage::capture);
    let bar = app
        .world_mut()
        .spawn((
            CommandBar,
            Visibility::Hidden,
            RevealFixture::waiting(0, OpenId(7)),
            CommandBarRenderedOpen(OpenId(7)),
        ))
        .id();
    app.update();
    assert!(
        app.world()
            .get::<PendingCommandBarReveal>(bar)
            .unwrap()
            .last_retry
            .is_none()
    );

    app.world_mut()
        .entity_mut(bar)
        .insert(CommandBarRenderedOpen(OpenId(6)));
    app.update();
    assert!(
        app.world()
            .get::<PendingCommandBarReveal>(bar)
            .unwrap()
            .last_retry
            .is_none()
    );
}

#[test]
fn hidden_prewarmed_modal_is_not_command_bar_open() {
    let mut app = App::new();
    app.add_plugins(bevy_app::TaskPoolPlugin::default());
    app.world_mut().spawn((
        CommandBar,
        Node {
            display: Display::Flex,
            ..Default::default()
        },
        Visibility::Hidden,
    ));

    app.update();

    let mut query = app.world_mut().query_filtered::<(
        &Node,
        &Visibility,
        Has<KeyboardOwner>,
        Has<vmux_contract::overlay::OverlayShownInline>,
    ), With<CommandBar>>();
    let open = OverlayState::from_surfaces(query.iter(app.world())).owns_input();
    assert!(!open);
}

#[test]
fn command_bar_modal_prewarms_hidden_and_renderable() {
    let mut app = App::new();
    app.add_plugins(bevy_app::TaskPoolPlugin::default())
        .add_systems(Update, prewarm);
    let modal = app
        .world_mut()
        .spawn((
            CommandBar,
            Node {
                display: Display::None,
                ..Default::default()
            },
            Visibility::Hidden,
        ))
        .id();

    app.update();

    let node = app.world().get::<Node>(modal).unwrap();
    let visibility = app.world().get::<Visibility>(modal).unwrap();
    let reveal = app.world().get::<PendingCommandBarReveal>(modal).unwrap();

    assert_eq!(node.display, Display::Flex);
    assert_eq!(*visibility, Visibility::Hidden);
    assert_eq!(reveal.open_id, OpenId::NONE);
    assert!(app.world().get::<KeyboardOwner>(modal).is_none());
}

#[test]
fn ready_command_bar_modal_still_prewarms_hidden_and_renderable() {
    let mut app = App::new();
    app.add_plugins(bevy_app::TaskPoolPlugin::default())
        .add_systems(Update, prewarm);
    let modal = app
        .world_mut()
        .spawn((
            CommandBar,
            CommandBarReady,
            Node {
                display: Display::None,
                ..Default::default()
            },
            Visibility::Hidden,
        ))
        .id();

    app.update();

    let node = app.world().get::<Node>(modal).unwrap();
    let visibility = app.world().get::<Visibility>(modal).unwrap();
    let reveal = app.world().get::<PendingCommandBarReveal>(modal).unwrap();

    assert_eq!(node.display, Display::Flex);
    assert_eq!(*visibility, Visibility::Hidden);
    assert_eq!(reveal.open_id, OpenId::NONE);
}

#[test]
fn command_bar_reveal_waits_for_matching_open_id() {
    let mut app = RevealFixture::reveal_app();
    let modal = app
        .world_mut()
        .spawn((
            CommandBar,
            Visibility::Hidden,
            RevealFixture::waiting(1, OpenId(7)),
            CommandBarRenderedOpen(OpenId(6)),
        ))
        .id();
    app.update();
    assert_eq!(
        app.world()
            .get::<PendingCommandBarReveal>(modal)
            .unwrap()
            .frames,
        2
    );
    assert_eq!(
        app.world().get::<Visibility>(modal),
        Some(&Visibility::Hidden)
    );

    app.world_mut()
        .entity_mut(modal)
        .insert(CommandBarRenderedOpen(OpenId(7)));
    app.update();
    assert!(app.world().get::<PendingCommandBarReveal>(modal).is_none());
    assert_eq!(
        app.world().get::<Visibility>(modal),
        Some(&Visibility::Visible)
    );
}

#[test]
fn command_bar_reveal_falls_back_when_rendered_event_is_missing() {
    let mut app = RevealFixture::reveal_app();
    let modal = app
        .world_mut()
        .spawn((
            CommandBar,
            Visibility::Hidden,
            RevealFixture::waiting(10, OpenId(7)),
        ))
        .id();
    app.update();
    assert!(app.world().get::<PendingCommandBarReveal>(modal).is_none());
    assert_eq!(
        app.world().get::<Visibility>(modal),
        Some(&Visibility::Visible)
    );
}

#[test]
fn command_bar_reveal_does_not_require_texture_after_rendered_event() {
    let mut app = RevealFixture::reveal_app();
    let modal = app
        .world_mut()
        .spawn((
            CommandBar,
            Visibility::Hidden,
            RevealFixture::waiting(2, OpenId(7)),
            CommandBarRenderedOpen(OpenId(7)),
        ))
        .id();
    app.update();
    assert!(app.world().get::<PendingCommandBarReveal>(modal).is_none());
    assert_eq!(
        app.world().get::<Visibility>(modal),
        Some(&Visibility::Visible)
    );
}

#[test]
fn native_command_bar_waits_for_size_and_rendered_ack() {
    let mut app = RevealFixture::reveal_app();
    let modal = app
        .world_mut()
        .spawn((
            CommandBar,
            WebviewWindowed,
            Visibility::Hidden,
            RevealFixture::waiting(10, OpenId(7)),
            CommandBarNativeSize {
                width: 640.0,
                height: 360.0,
                shell_left: 0.0,
                shell_top: 0.0,
                shell_width: 640.0,
                shell_height: 360.0,
            },
        ))
        .id();
    app.update();
    assert_eq!(
        app.world()
            .get::<PendingCommandBarReveal>(modal)
            .unwrap()
            .frames,
        11
    );

    app.world_mut()
        .entity_mut(modal)
        .insert(CommandBarRenderedOpen(OpenId(7)));
    app.update();
    assert!(app.world().get::<PendingCommandBarReveal>(modal).is_none());
    assert_eq!(
        app.world().get::<Visibility>(modal),
        Some(&Visibility::Visible)
    );
}

#[test]
fn native_command_bar_aborts_stalled_reveal() {
    let mut app = RevealFixture::reveal_app();
    let now = Instant::now();
    let mut pending = RevealFixture::waiting(0, OpenId(7));
    pending.started_at = Some(now - (NATIVE_REVEAL_TIMEOUT - Duration::from_secs(1)));
    let modal = app
        .world_mut()
        .spawn((CommandBar, WebviewWindowed, Visibility::Hidden, pending))
        .id();
    app.update();
    assert!(app.world().get::<PendingCommandBarReveal>(modal).is_some());

    app.world_mut()
        .get_mut::<PendingCommandBarReveal>(modal)
        .unwrap()
        .started_at = Some(now - NATIVE_REVEAL_TIMEOUT);
    app.update();
    assert!(app.world().get::<PendingCommandBarReveal>(modal).is_none());
    assert_eq!(
        app.world().get::<Visibility>(modal),
        Some(&Visibility::Hidden)
    );
}

#[test]
fn native_overlay_waits_for_rendered_ack() {
    let mut app = RevealFixture::reveal_app();
    let modal = app
        .world_mut()
        .spawn((
            CommandBar,
            WebviewNativeOverlay,
            Visibility::Hidden,
            RevealFixture::waiting(10, OpenId(7)),
        ))
        .id();
    app.update();
    assert_eq!(
        app.world()
            .get::<PendingCommandBarReveal>(modal)
            .unwrap()
            .frames,
        11
    );

    app.world_mut()
        .entity_mut(modal)
        .insert(CommandBarRenderedOpen(OpenId(7)));
    app.update();
    assert!(app.world().get::<PendingCommandBarReveal>(modal).is_none());
    assert_eq!(
        app.world().get::<Visibility>(modal),
        Some(&Visibility::Visible)
    );
}

#[test]
fn native_command_bar_stalled_reveal_stays_hidden() {
    let mut app = RevealFixture::reveal_app();
    let mut pending = RevealFixture::waiting(u8::MAX, OpenId(7));
    pending.started_at = Some(Instant::now() - NATIVE_REVEAL_TIMEOUT);
    let modal = app
        .world_mut()
        .spawn((CommandBar, WebviewWindowed, Visibility::Hidden, pending))
        .id();
    app.update();
    assert!(app.world().get::<PendingCommandBarReveal>(modal).is_none());
    assert_eq!(
        app.world().get::<Visibility>(modal),
        Some(&Visibility::Hidden)
    );
}

#[test]
fn native_command_bar_does_not_timeout_from_rapid_updates() {
    let mut app = RevealFixture::reveal_app();
    let modal = app
        .world_mut()
        .spawn((
            CommandBar,
            WebviewWindowed,
            Visibility::Hidden,
            RevealFixture::waiting(0, OpenId(7)),
        ))
        .id();
    for _ in 0..256 {
        app.update();
    }
    assert!(app.world().get::<PendingCommandBarReveal>(modal).is_some());
    assert_eq!(
        app.world().get::<Visibility>(modal),
        Some(&Visibility::Hidden)
    );
}

#[test]
fn command_bar_reveal_without_payload_rejects_size() {
    let mut app = RevealFixture::reveal_app();
    app.add_plugins((vmux_ecs::UiIpcPlugin, surface::SurfacePlugin));
    let modal = app
        .world_mut()
        .spawn((
            CommandBar,
            Visibility::Hidden,
            PendingCommandBarReveal {
                payload: None,
                ..RevealFixture::waiting(0, OpenId(7))
            },
        ))
        .id();
    app.finish();
    app.cleanup();
    app.world_mut().trigger(vmux_ecs::UiEvent {
        page: modal,
        payload: RevealFixture::size_event(),
    });
    app.world_mut().flush();
    assert!(app.world().get::<CommandBarNativeSize>(modal).is_none());
}

#[test]
fn native_command_bar_accepts_hidden_open_size() {
    let mut app = RevealFixture::reveal_app();
    app.add_plugins((vmux_ecs::UiIpcPlugin, surface::SurfacePlugin));
    let modal = app
        .world_mut()
        .spawn((
            CommandBar,
            WebviewWindowed,
            Visibility::Hidden,
            RevealFixture::waiting(0, OpenId(7)),
        ))
        .id();
    app.finish();
    app.cleanup();
    app.world_mut().trigger(vmux_ecs::UiEvent {
        page: modal,
        payload: RevealFixture::size_event(),
    });
    app.world_mut().flush();
    assert!(app.world().get::<CommandBarNativeSize>(modal).is_some());
    assert_eq!(
        app.world()
            .get::<CommandBarRenderedOpen>(modal)
            .map(|r| r.0),
        Some(OpenId(7))
    );
    app.update();
    assert_eq!(
        app.world()
            .get::<PendingCommandBarReveal>(modal)
            .unwrap()
            .frames,
        1
    );
}

#[derive(Resource, Default)]
struct EmittedToPage(Vec<(Entity, CommandBarUiStatePatch)>);

impl EmittedToPage {
    fn capture(trigger: On<UiStateWrite<CommandBarUiState>>, mut emitted: ResMut<Self>) {
        emitted
            .0
            .push((trigger.event().webview, trigger.event().update.clone()));
    }

    fn panel_app() -> App {
        let mut app = App::new();
        app.add_message::<CommandInvocation>()
            .add_message::<CommandBarToggleRequest>()
            .add_message::<CommandBarEditPageRequest>()
            .add_message::<CommandBarPathRequest>()
            .add_message::<CommandBarCommandsRequest>()
            .add_message::<CommandBarOpenRequest>()
            .add_message::<CommandBarOpenIntent>()
            .add_message::<RestoreKeyboardToStack>()
            .add_message::<LauncherDismissRequest>()
            .init_resource::<Self>()
            .add_plugins(RequestsPlugin)
            .add_observer(Self::capture)
            .add_observer(close_panel)
            .configure_sets(
                Update,
                (ControllerSet::ReadIntents, ControllerSet::Open).chain(),
            )
            .add_systems(Update, open.in_set(ControllerSet::Open));
        app.world_mut().spawn((
            CommandBarWorkspaceSnapshot::default(),
            CommandBarProjectRoots::default(),
            CommandBarContextSnapshot::default(),
            CommandBarPagesSnapshot::default(),
            CommandBarWorkSnapshot::default(),
        ));
        app
    }

    fn targets(app: &App) -> Vec<Entity> {
        app.world()
            .resource::<Self>()
            .0
            .iter()
            .map(|(webview, _)| *webview)
            .collect()
    }

    fn open_payload(app: &App) -> CommandBarOpenEvent {
        let (_, patch) = app
            .world()
            .resource::<Self>()
            .0
            .iter()
            .find(|(_, patch)| patch.snapshot.is_some())
            .expect("no open payload emitted");
        let snapshot = patch.snapshot.as_ref().unwrap();
        *snapshot.clone()
    }

    fn send(app: &mut App, id: &str) {
        match id {
            "command_bar_open" => {
                app.world_mut().write_message(CommandBarToggleRequest);
            }
            "command_bar_edit_page" => {
                app.world_mut().write_message(CommandBarEditPageRequest);
            }
            "command_bar_open_path" => {
                app.world_mut().write_message(CommandBarPathRequest);
            }
            "command_bar_open_commands" => {
                app.world_mut().write_message(CommandBarCommandsRequest);
            }
            _ => {
                app.world_mut()
                    .write_message(CommandInvocation::new(Entity::PLACEHOLDER, id));
            }
        }
        app.update();
    }
}

#[test]
fn opening_the_command_bar_pushes_the_payload_to_the_layout_page() {
    let mut app = EmittedToPage::panel_app();
    let layout = app.world_mut().spawn(RendersLauncherPanel).id();

    EmittedToPage::send(&mut app, "command_bar_open");

    assert_eq!(EmittedToPage::targets(&app), vec![layout]);
}

#[test]
fn the_start_page_gets_the_same_empty_command_bar_as_every_other_page() {
    let mut app = EmittedToPage::panel_app();
    let layout = app.world_mut().spawn(RendersLauncherPanel).id();
    let stack = app.world_mut().spawn(()).id();
    app.world_mut().spawn((
        HostsLauncher,
        HostsPage,
        PageMetadata {
            url: "vmux://start/".to_string(),
            ..Default::default()
        },
        ChildOf(stack),
    ));
    app.world_mut()
        .run_system_once(move |mut state: Single<&mut CommandBarWorkspaceSnapshot>| {
            state.stack = Some(stack);
        })
        .unwrap();

    EmittedToPage::send(&mut app, "command_bar_open");

    assert_eq!(EmittedToPage::targets(&app), vec![layout]);
    assert_eq!(EmittedToPage::open_payload(&app).url, "");
}

#[test]
fn toggling_an_open_command_bar_asks_the_page_to_close_it() {
    let mut app = EmittedToPage::panel_app();
    let layout = app
        .world_mut()
        .spawn((RendersLauncherPanel, CommandBarPanelActive))
        .id();

    EmittedToPage::send(&mut app, "command_bar_open");

    assert_eq!(EmittedToPage::targets(&app), vec![layout]);
    assert!(!EmittedToPage::open_payload(&app).open_id.is_open());
}

#[test]
fn opening_with_a_query_keeps_an_open_command_bar_open_and_updates_query() {
    let mut app = EmittedToPage::panel_app();
    let layout = app
        .world_mut()
        .spawn((RendersLauncherPanel, CommandBarPanelActive))
        .id();

    app.world_mut()
        .write_message(CommandBarOpenRequest::query("Compare laptops"));
    app.update();

    assert_eq!(EmittedToPage::targets(&app), vec![layout]);
    let payload = EmittedToPage::open_payload(&app);
    assert!(payload.open_id.is_open());
    assert_eq!(payload.url, "Compare laptops");
}

#[test]
fn a_surface_opening_under_the_launcher_closes_the_panel_too() {
    let mut app = EmittedToPage::panel_app();
    app.add_systems(Update, dismiss_requested);
    let layout = app
        .world_mut()
        .spawn((RendersLauncherPanel, CommandBarPanelActive))
        .id();
    app.world_mut().write_message(LauncherDismissRequest);

    app.update();

    assert_eq!(
        EmittedToPage::targets(&app),
        vec![layout],
        "the launcher is drawn by the layout page here, so closing only the overlay window \
         leaves it on screen"
    );
    assert!(!EmittedToPage::open_payload(&app).open_id.is_open());
}

#[test]
fn page_dismiss_request_closes_the_panel() {
    let mut app = EmittedToPage::panel_app();
    app.add_plugins((
        vmux_ecs::UiIpcPlugin,
        vmux_ecs::UiIpcEventPlugin::<(DismissRequest,)>::default(),
    ))
    .add_observer(dismiss);
    app.world_mut().spawn((
        CommandBar,
        Node {
            display: Display::None,
            ..Default::default()
        },
        Visibility::Hidden,
    ));
    let layout = app.world_mut().spawn(RendersLauncherPanel).id();

    app.world_mut()
        .trigger(vmux_ecs::UiEvent::<DismissRequest> {
            page: layout,
            payload: DismissRequest,
        });
    app.world_mut().flush();

    assert_eq!(EmittedToPage::targets(&app), vec![layout]);
    assert!(!EmittedToPage::open_payload(&app).open_id.is_open());
}

#[test]
fn open_page_in_command_bar_marks_payload_as_in_place_target() {
    let mut app = EmittedToPage::panel_app();
    app.world_mut().spawn(RendersLauncherPanel);

    EmittedToPage::send(&mut app, "command_bar_edit_page");

    assert_eq!(
        EmittedToPage::open_payload(&app).target,
        Some(OpenTarget::InPlace)
    );
}

#[test]
fn deactivation_closes_the_panel_and_modal_without_restoring_keyboard_focus() {
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        vmux_ecs::time::TimePlugin,
        vmux_ecs::UiIpcPlugin,
        vmux_contract::agent::AgentRequestDispatchPlugin,
        vmux_feature::RegistryPlugin,
        CommandPlugin::default(),
        ControllerPlugin,
    ))
    .init_resource::<BinIpcEventRawChannel>()
    .init_resource::<EmittedToPage>()
    .add_observer(EmittedToPage::capture);
    let stack = app.world_mut().spawn_empty().id();
    app.world_mut().spawn(CommandBarWorkspaceSnapshot {
        stack: Some(stack),
        ..Default::default()
    });
    let modal = app
        .world_mut()
        .spawn((
            CommandBar,
            Node {
                display: Display::Flex,
                ..Default::default()
            },
            Visibility::Visible,
            KeyboardOwner,
            CommandBarRenderedOpen(OpenId(1)),
        ))
        .id();
    let layout = app
        .world_mut()
        .spawn((RendersLauncherPanel, CommandBarPanelActive))
        .id();
    app.world_mut()
        .trigger(vmux_ecs::UiEvent::<DeactivateRequest> {
            page: layout,
            payload: DeactivateRequest,
        });
    app.world_mut().flush();
    assert_eq!(
        *app.world().get::<Visibility>(modal).unwrap(),
        Visibility::Hidden
    );
    assert_eq!(
        app.world().get::<Node>(modal).unwrap().display,
        Display::None
    );
    assert!(app.world().get::<KeyboardOwner>(modal).is_none());
    assert!(!EmittedToPage::open_payload(&app).open_id.is_open());
    assert!(
        app.world()
            .resource::<Messages<RestoreKeyboardToStack>>()
            .is_empty()
    );
}

#[test]
fn dismiss_action_closes_command_bar_modal_in_one_pass() {
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        vmux_ecs::time::TimePlugin,
        vmux_ecs::UiIpcPlugin,
        vmux_contract::agent::AgentRequestDispatchPlugin,
        vmux_feature::RegistryPlugin,
        CommandPlugin::default(),
    ))
    .add_plugins(ControllerPlugin)
    .add_message::<RestoreKeyboardToStack>()
    .init_resource::<BinIpcEventRawChannel>();
    app.world_mut()
        .spawn(CommandBarWorkspaceSnapshot::default());

    let modal = app
        .world_mut()
        .spawn((
            CommandBar,
            Node {
                display: Display::Flex,
                ..Default::default()
            },
            Visibility::Visible,
            KeyboardOwner,
            CommandBarRenderedOpen(OpenId(1)),
        ))
        .id();

    app.world_mut()
        .trigger(vmux_ecs::UiEvent::<DismissRequest> {
            page: modal,
            payload: DismissRequest,
        });
    app.world_mut().flush();

    let vis_after_close = *app.world().get::<Visibility>(modal).unwrap();
    let display_after_close = app.world().get::<Node>(modal).unwrap().display;
    let has_kb_after_close = app.world().get::<KeyboardOwner>(modal).is_some();
    let has_rendered_after_close = app.world().get::<CommandBarRenderedOpen>(modal).is_some();
    let has_pending_after_close = app.world().get::<PendingCommandBarReveal>(modal).is_some();

    assert_eq!(
        vis_after_close,
        Visibility::Hidden,
        "modal should be hidden after dismiss"
    );
    assert_eq!(
        display_after_close,
        Display::None,
        "modal should have display None after dismiss"
    );
    assert!(
        !has_kb_after_close,
        "KeyboardOwner should be removed after dismiss"
    );
    assert!(
        !has_rendered_after_close,
        "CommandBarRenderedOpen should be cleared after dismiss"
    );
    assert!(
        !has_pending_after_close,
        "PendingCommandBarReveal should be cleared after dismiss"
    );

    app.world_mut().run_system_once(prewarm).unwrap();

    let vis_after_prewarm = *app.world().get::<Visibility>(modal).unwrap();
    let display_after_prewarm = app.world().get::<Node>(modal).unwrap().display;
    let has_kb_after_prewarm = app.world().get::<KeyboardOwner>(modal).is_some();
    let pending_open_id_after_prewarm = app
        .world()
        .get::<PendingCommandBarReveal>(modal)
        .map(|p| p.open_id);

    assert_eq!(
        vis_after_prewarm,
        Visibility::Hidden,
        "modal must stay hidden after prewarm"
    );
    assert!(
        !has_kb_after_prewarm,
        "KeyboardOwner must not return after prewarm"
    );
    assert!(
        !OverlayState::resolve(
            display_after_prewarm,
            Visibility::Hidden,
            has_kb_after_prewarm,
            false
        )
        .owns_input(),
        "is_command_bar_open must report false after dismiss + prewarm"
    );
    if let Some(open_id) = pending_open_id_after_prewarm {
        assert_eq!(
            open_id,
            OpenId::NONE,
            "prewarm should re-arm reveal at OpenId::NONE until open bumps it"
        );
    }
}

#[test]
fn command_bar_open_runs_after_tab_commands() {
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        vmux_ecs::time::TimePlugin,
        vmux_ecs::UiIpcPlugin,
        vmux_contract::agent::AgentRequestDispatchPlugin,
        vmux_feature::RegistryPlugin,
        CommandPlugin::default(),
    ))
    .add_plugins(ControllerPlugin);

    let mut schedules = app.world_mut().remove_resource::<Schedules>().unwrap();
    let mut update = schedules.remove(Update).unwrap();
    update.initialize(app.world_mut()).unwrap();
    let graph = update.graph();
    let tab_command_set = graph
        .system_sets
        .get_key(vmux_contract::workspace::StackCommandSet.intern())
        .unwrap();
    let read_command_systems = graph.systems_in_set(ReadCommandRequests.intern()).unwrap();
    let tab_command_systems = graph
        .systems_in_set(vmux_contract::workspace::StackCommandSet.intern())
        .unwrap();
    let command_bar_open_system = read_command_systems
        .iter()
        .copied()
        .find(|system| !tab_command_systems.contains(system))
        .unwrap();

    assert!(graph.dependency().graph().contains_edge(
        NodeId::Set(tab_command_set),
        NodeId::System(command_bar_open_system)
    ));
}

#[test]
fn pending_reveal_is_active_only_with_real_open_id() {
    let mut reveal = PendingCommandBarReveal {
        frames: 0,
        open_id: OpenId::NONE,
        payload: None,
        started_at: None,
        last_retry: None,
    };
    assert!(!reveal.open_id.is_open());
    reveal.open_id = OpenId(7);
    reveal.started_at = Some(Instant::now());
    assert!(reveal.open_id.is_open());
}
