use super::*;
use crate::host::snapshot::{
    CommandBarContextSnapshot, CommandBarPagesSnapshot, CommandBarProjectRoots,
    CommandBarWorkSnapshot,
};
use crate::{
    CommandBarContribution, CommandBarContributionFilter, CommandBarOpenProjection,
    CommandDefinition, CommandInvocation, CommandPlugin, HostsLauncher, LocalizedCommandName,
    ProjectedCommandBarOpen,
};
use bevy_ecs::system::RunSystemOnce;
use vmux_api::command_bar::{
    CommandBarOpenEvent, CommandBarSizeEvent, CommandBarUiState, CommandBarUiStatePatch,
};
use vmux_api::open_target::OpenTarget;
use vmux_api::protocol::AgentCommandTool;
use vmux_ecs::page::HostsPage;
use vmux_ecs::time::TimePlugin;
use vmux_ecs::{PageMetadata, UiStateWrite};
use vmux_i18n::Locale;
use vmux_layout::{DismissTopOverlay, Overlay, OverlayBehavior, OverlaySize};
use vmux_manifest::command::{
    CommandBarEmitReady, CommandBarFocusRequested, CommandBarNativeOverlay, CommandBarWindowed,
};
use vmux_manifest::manifest::FeatureManifest;

#[test]
fn command_bar_mcp_definitions_are_the_dispatchable_command_set() {
    let manifest: &'static FeatureManifest = crate::Feature::MANIFEST.into();
    let definitions = manifest
        .commands
        .iter()
        .cloned()
        .map(vmux_command::CommandDefinition::from)
        .collect::<Vec<_>>();
    let tools = definitions
        .iter()
        .filter_map(|definition| AgentCommandTool::try_from(definition).ok())
        .filter(|tool| {
            let invocation = CommandInvocation::from((Entity::PLACEHOLDER, &tool.name));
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
        let invocation = CommandInvocation::from((Entity::PLACEHOLDER, tool.name));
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
    let browser = CommandDefinition {
        id: "browser_prev_page".into(),
        label: "Back".into(),
        group: "Browser > Navigation".into(),
        ..Default::default()
    };
    let pane = CommandDefinition {
        id: "close_pane".into(),
        label: "Close Pane".into(),
        group: "Layout > Pane".into(),
        ..Default::default()
    };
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
        app.add_plugins((bevy_app::TaskPoolPlugin::default(), OverlayPlugin))
            .add_systems(Update, reveal);
        app
    }

    fn size_event() -> CommandBarSizeEvent {
        CommandBarSizeEvent {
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
fn command_bar_open_payload_retries_only_when_surface_is_emit_ready() {
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        vmux_ecs::UiIpcPlugin,
        OverlayPlugin,
        surface::SurfacePlugin,
    ))
    .insert_resource(EmittedToPage::default())
    .add_observer(EmittedToPage::capture);
    let bar = app
        .world_mut()
        .spawn((
            CommandBar,
            Overlay,
            OverlayOpen(false),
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

    app.world_mut().entity_mut(bar).insert(CommandBarEmitReady);
    app.update();
    assert!(
        app.world()
            .get::<PendingCommandBarReveal>(bar)
            .unwrap()
            .last_retry
            .is_some()
    );
    assert_eq!(EmittedToPage::targets(&app), vec![bar]);
}

#[test]
fn command_bar_modal_prewarms_without_claiming_open_or_keyboard() {
    let mut app = App::new();
    app.add_plugins(bevy_app::TaskPoolPlugin::default())
        .add_systems(Update, prewarm);
    let modal = app
        .world_mut()
        .spawn((CommandBar, Overlay, OverlayOpen(false)))
        .id();

    app.update();

    let reveal = app.world().get::<PendingCommandBarReveal>(modal).unwrap();
    assert_eq!(reveal.open_id, OpenId::NONE);
    assert!(!app.world().get::<OverlayOpen>(modal).unwrap().0);
    assert!(app.world().get::<KeyboardOwner>(modal).is_none());
}

#[test]
fn ready_command_bar_modal_still_prewarms_hidden_and_renderable() {
    let mut app = App::new();
    app.add_plugins(bevy_app::TaskPoolPlugin::default())
        .add_systems(Update, prewarm);
    let modal = app
        .world_mut()
        .spawn((CommandBar, CommandBarReady, Overlay, OverlayOpen(false)))
        .id();

    app.update();

    let reveal = app.world().get::<PendingCommandBarReveal>(modal).unwrap();
    assert_eq!(reveal.open_id, OpenId::NONE);
    assert!(!app.world().get::<OverlayOpen>(modal).unwrap().0);
}

#[test]
fn command_bar_reveal_waits_for_matching_open_id() {
    let mut app = RevealFixture::reveal_app();
    let modal = app
        .world_mut()
        .spawn((
            CommandBar,
            Overlay,
            OverlayOpen(false),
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
    assert!(!app.world().get::<OverlayOpen>(modal).unwrap().0);

    app.world_mut()
        .entity_mut(modal)
        .insert(CommandBarRenderedOpen(OpenId(7)));
    app.update();
    assert!(app.world().get::<PendingCommandBarReveal>(modal).is_none());
    assert!(app.world().get::<OverlayOpen>(modal).unwrap().0);
}

#[test]
fn command_bar_reveal_falls_back_when_rendered_event_is_missing() {
    let mut app = RevealFixture::reveal_app();
    let modal = app
        .world_mut()
        .spawn((
            CommandBar,
            Overlay,
            OverlayOpen(false),
            RevealFixture::waiting(10, OpenId(7)),
        ))
        .id();
    app.update();
    assert!(app.world().get::<PendingCommandBarReveal>(modal).is_none());
    assert!(app.world().get::<OverlayOpen>(modal).unwrap().0);
}

#[test]
fn command_bar_reveal_does_not_require_texture_after_rendered_event() {
    let mut app = RevealFixture::reveal_app();
    let modal = app
        .world_mut()
        .spawn((
            CommandBar,
            Overlay,
            OverlayOpen(false),
            RevealFixture::waiting(2, OpenId(7)),
            CommandBarRenderedOpen(OpenId(7)),
        ))
        .id();
    app.update();
    assert!(app.world().get::<PendingCommandBarReveal>(modal).is_none());
    assert!(app.world().get::<OverlayOpen>(modal).unwrap().0);
}

#[test]
fn native_command_bar_waits_for_size_and_rendered_ack() {
    let mut app = RevealFixture::reveal_app();
    let modal = app
        .world_mut()
        .spawn((
            CommandBar,
            CommandBarWindowed,
            Overlay,
            OverlayOpen(false),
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
    assert!(app.world().get::<OverlayOpen>(modal).unwrap().0);
}

#[test]
fn native_command_bar_aborts_stalled_reveal() {
    let mut app = RevealFixture::reveal_app();
    let now = Instant::now();
    let mut pending = RevealFixture::waiting(0, OpenId(7));
    pending.started_at = Some(now - (NATIVE_REVEAL_TIMEOUT - Duration::from_secs(1)));
    let modal = app
        .world_mut()
        .spawn((
            CommandBar,
            CommandBarWindowed,
            Overlay,
            OverlayOpen(false),
            pending,
        ))
        .id();
    app.update();
    assert!(app.world().get::<PendingCommandBarReveal>(modal).is_some());

    app.world_mut()
        .get_mut::<PendingCommandBarReveal>(modal)
        .unwrap()
        .started_at = Some(now - NATIVE_REVEAL_TIMEOUT);
    app.update();
    assert!(app.world().get::<PendingCommandBarReveal>(modal).is_none());
    assert!(!app.world().get::<OverlayOpen>(modal).unwrap().0);
}

#[test]
fn native_overlay_waits_for_rendered_ack() {
    let mut app = RevealFixture::reveal_app();
    let modal = app
        .world_mut()
        .spawn((
            CommandBar,
            CommandBarNativeOverlay,
            Overlay,
            OverlayOpen(false),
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
    assert!(app.world().get::<OverlayOpen>(modal).unwrap().0);
}

#[test]
fn native_command_bar_stalled_reveal_stays_hidden() {
    let mut app = RevealFixture::reveal_app();
    let mut pending = RevealFixture::waiting(u8::MAX, OpenId(7));
    pending.started_at = Some(Instant::now() - NATIVE_REVEAL_TIMEOUT);
    let modal = app
        .world_mut()
        .spawn((
            CommandBar,
            CommandBarWindowed,
            Overlay,
            OverlayOpen(false),
            pending,
        ))
        .id();
    app.update();
    assert!(app.world().get::<PendingCommandBarReveal>(modal).is_none());
    assert!(!app.world().get::<OverlayOpen>(modal).unwrap().0);
}

#[test]
fn native_command_bar_does_not_timeout_from_rapid_updates() {
    let mut app = RevealFixture::reveal_app();
    let modal = app
        .world_mut()
        .spawn((
            CommandBar,
            CommandBarWindowed,
            Overlay,
            OverlayOpen(false),
            RevealFixture::waiting(0, OpenId(7)),
        ))
        .id();
    for _ in 0..256 {
        app.update();
    }
    assert!(app.world().get::<PendingCommandBarReveal>(modal).is_some());
    assert!(!app.world().get::<OverlayOpen>(modal).unwrap().0);
}

#[test]
fn command_bar_reveal_without_payload_rejects_size() {
    let mut app = RevealFixture::reveal_app();
    app.add_plugins((vmux_ecs::UiIpcPlugin, surface::SurfacePlugin));
    let modal = app
        .world_mut()
        .spawn((
            CommandBar,
            Overlay,
            OverlayOpen(false),
            OverlaySize::default(),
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

#[derive(Resource, Default)]
struct FocusRequests(Vec<Entity>);

impl FocusRequests {
    fn capture(trigger: On<CommandBarFocusRequested>, mut requests: ResMut<Self>) {
        requests.0.push(trigger.event().target);
    }
}

#[test]
fn native_command_bar_accepts_hidden_open_size_and_resizes_overlay() {
    let mut app = RevealFixture::reveal_app();
    app.add_plugins((vmux_ecs::UiIpcPlugin, surface::SurfacePlugin))
        .init_resource::<FocusRequests>()
        .add_observer(FocusRequests::capture);
    let modal = app
        .world_mut()
        .spawn((
            CommandBar,
            CommandBarWindowed,
            Overlay,
            OverlayOpen(false),
            OverlaySize::default(),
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
    assert_eq!(app.world().resource::<FocusRequests>().0, vec![modal]);
    assert_eq!(
        app.world()
            .get::<CommandBarRenderedOpen>(modal)
            .map(|r| r.0),
        Some(OpenId(7))
    );
    app.update();
    assert_eq!(
        app.world().get::<OverlaySize>(modal),
        Some(&OverlaySize {
            width: 500.0,
            height: 300.0,
        })
    );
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
        app.add_plugins(OverlayPlugin)
            .add_message::<CommandInvocation>()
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
                (CommandBarSet::ReadIntents, CommandBarSet::Open)
                    .chain()
                    .before(OverlaySet::Apply),
            )
            .add_systems(
                Update,
                (open, ApplyDeferred).chain().in_set(CommandBarSet::Open),
            );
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
                    .write_message(CommandInvocation::from((Entity::PLACEHOLDER, id)));
            }
        }
        app.update();
    }
}

#[test]
fn opening_the_command_bar_pushes_the_payload_and_opens_overlay() {
    let mut app = EmittedToPage::panel_app();
    let bar = app
        .world_mut()
        .spawn((CommandBar, Overlay, OverlayOpen(false)))
        .id();
    let layout = app.world_mut().spawn(RendersLauncherPanel).id();

    EmittedToPage::send(&mut app, "command_bar_open");

    assert_eq!(EmittedToPage::targets(&app), vec![layout]);
    assert!(app.world().get::<OverlayOpen>(bar).unwrap().0);
}

#[test]
fn dismissing_top_overlay_closes_command_bar_panel_and_restores_focus() {
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        TimePlugin,
        vmux_ecs::UiIpcPlugin,
        vmux_manifest::RegistryPlugin,
        OverlayPlugin,
        CommandPlugin { command_bar: true },
    ))
    .init_resource::<EmittedToPage>()
    .add_observer(EmittedToPage::capture);
    let stack = app.world_mut().spawn_empty().id();
    app.world_mut().spawn(CommandBarWorkspaceSnapshot {
        stack: Some(stack),
        ..Default::default()
    });
    app.world_mut().spawn(CommandBarProjectRoots::default());
    app.world_mut().spawn(CommandBarContextSnapshot::default());
    let layout = app.world_mut().spawn(RendersLauncherPanel).id();
    app.update();

    app.world_mut()
        .write_message(CommandBarOpenRequest::from("hello"));
    app.update();
    let bar = app
        .world_mut()
        .query_filtered::<Entity, With<CommandBar>>()
        .single(app.world())
        .unwrap();
    assert!(app.world().get::<OverlayOpen>(bar).unwrap().0);
    assert!(app.world().get::<CommandBarPanelActive>(layout).is_some());

    app.world_mut().write_message(DismissTopOverlay);
    app.update();

    assert!(!app.world().get::<OverlayOpen>(bar).unwrap().0);
    assert!(app.world().get::<CommandBarPanelActive>(layout).is_none());
    let restored: Vec<_> = app
        .world_mut()
        .resource_mut::<Messages<RestoreKeyboardToStack>>()
        .drain()
        .map(|msg| msg.stack)
        .collect();
    assert_eq!(restored, vec![stack]);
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
    let bar = app
        .world_mut()
        .spawn((CommandBar, Overlay, OverlayOpen(true)))
        .id();
    let layout = app
        .world_mut()
        .spawn((RendersLauncherPanel, CommandBarPanelActive))
        .id();

    EmittedToPage::send(&mut app, "command_bar_open");

    assert_eq!(EmittedToPage::targets(&app), vec![layout]);
    assert!(!bool::from(EmittedToPage::open_payload(&app).open_id));
    assert!(!app.world().get::<OverlayOpen>(bar).unwrap().0);
}

#[test]
fn opening_with_a_query_keeps_an_open_command_bar_open_and_updates_query() {
    let mut app = EmittedToPage::panel_app();
    let layout = app
        .world_mut()
        .spawn((RendersLauncherPanel, CommandBarPanelActive))
        .id();

    app.world_mut()
        .write_message(CommandBarOpenRequest::from("Compare laptops"));
    app.update();

    assert_eq!(EmittedToPage::targets(&app), vec![layout]);
    let payload = EmittedToPage::open_payload(&app);
    assert!(bool::from(payload.open_id));
    assert_eq!(payload.url, "Compare laptops");
}

#[test]
fn a_surface_opening_under_the_launcher_closes_the_panel_too() {
    let mut app = EmittedToPage::panel_app();
    app.add_systems(Update, dismiss_requested.before(OverlaySet::Apply));
    let bar = app
        .world_mut()
        .spawn((CommandBar, Overlay, OverlayOpen(true)))
        .id();
    let layout = app
        .world_mut()
        .spawn((RendersLauncherPanel, CommandBarPanelActive))
        .id();
    app.world_mut().write_message(LauncherDismissRequest);

    app.update();

    assert_eq!(EmittedToPage::targets(&app), vec![layout]);
    assert!(!bool::from(EmittedToPage::open_payload(&app).open_id));
    assert!(!app.world().get::<OverlayOpen>(bar).unwrap().0);
}

#[test]
fn page_dismiss_request_closes_the_panel() {
    let mut app = EmittedToPage::panel_app();
    app.add_plugins((
        vmux_ecs::UiIpcPlugin,
        vmux_ecs::UiIpcEventPlugin::<(DismissRequest,)>::default(),
    ))
    .add_observer(dismiss);
    app.world_mut()
        .spawn((CommandBar, Overlay, OverlayOpen(false)));
    let layout = app.world_mut().spawn(RendersLauncherPanel).id();

    app.world_mut()
        .trigger(vmux_ecs::UiEvent::<DismissRequest> {
            page: layout,
            payload: DismissRequest,
        });
    app.world_mut().flush();

    assert_eq!(EmittedToPage::targets(&app), vec![layout]);
    assert!(!bool::from(EmittedToPage::open_payload(&app).open_id));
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
        TimePlugin,
        vmux_ecs::UiIpcPlugin,
        vmux_manifest::RegistryPlugin,
        OverlayPlugin,
        CommandPlugin::default(),
        ControllerPlugin,
    ))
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
            Overlay,
            OverlayOpen(true),
            OverlayBehavior::default(),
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
    app.update();
    assert!(!app.world().get::<OverlayOpen>(modal).unwrap().0);
    assert!(app.world().get::<KeyboardOwner>(modal).is_none());
    assert!(!bool::from(EmittedToPage::open_payload(&app).open_id));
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
        TimePlugin,
        vmux_ecs::UiIpcPlugin,
        vmux_manifest::RegistryPlugin,
        OverlayPlugin,
        CommandPlugin::default(),
    ))
    .add_plugins(ControllerPlugin)
    .add_message::<RestoreKeyboardToStack>();
    app.world_mut()
        .spawn(CommandBarWorkspaceSnapshot::default());

    let modal = app
        .world_mut()
        .spawn((
            CommandBar,
            Overlay,
            OverlayOpen(true),
            OverlayBehavior::default(),
            KeyboardOwner,
            CommandBarRenderedOpen(OpenId(1)),
        ))
        .id();

    app.world_mut()
        .trigger(vmux_ecs::UiEvent::<DismissRequest> {
            page: modal,
            payload: DismissRequest,
        });
    app.update();

    assert!(!app.world().get::<OverlayOpen>(modal).unwrap().0);
    assert!(app.world().get::<KeyboardOwner>(modal).is_none());
    assert!(app.world().get::<CommandBarRenderedOpen>(modal).is_none());
    assert!(app.world().get::<PendingCommandBarReveal>(modal).is_none());

    app.world_mut().run_system_once(prewarm).unwrap();

    assert!(!app.world().get::<OverlayOpen>(modal).unwrap().0);
    assert!(app.world().get::<KeyboardOwner>(modal).is_none());
    assert_eq!(
        app.world()
            .get::<PendingCommandBarReveal>(modal)
            .map(|p| p.open_id),
        Some(OpenId::NONE)
    );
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
    assert!(!bool::from(reveal.open_id));
    reveal.open_id = OpenId(7);
    reveal.started_at = Some(Instant::now());
    assert!(bool::from(reveal.open_id));
}
