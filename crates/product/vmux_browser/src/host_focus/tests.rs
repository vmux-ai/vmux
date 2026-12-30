use std::time::Duration;

use super::*;
use bevy_input::prelude::*;
use vmux_contract::bookmark::{BookmarkContextMenuActive, BookmarkTextInputActive};
use vmux_contract::command_bar::CommandBarPanelActive;
use vmux_contract::layout::stack::{ActiveStack, LocalActiveStackBundle};
use vmux_contract::layout::surface::{LayoutCef, SurfaceBlocked, SurfaceHandoff};

struct FocusFixture;

impl FocusFixture {
    fn app() -> App {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            HostFocusPlugin,
        ))
        .insert_non_send(Browsers::default())
        .init_resource::<ButtonInput<KeyCode>>();
        app.world_mut()
            .spawn(LocalActiveStackBundle::from(ActiveStack::default()));
        app
    }

    fn set_focus(app: &mut App, stack: Entity) {
        let world = app.world_mut();
        let mut query = world.query::<&mut ActiveStack>();
        query.single_mut(world).unwrap().stack = Some(stack);
    }

    fn intent(app: &App) -> HostFocusIntent {
        app.world()
            .iter_entities()
            .find_map(|entity| entity.get::<HostFocusIntent>().copied())
            .unwrap()
    }

    fn keyboard_context(app: &App) -> KeyboardContext {
        app.world()
            .iter_entities()
            .find_map(|entity| entity.get::<KeyboardContext>().copied())
            .unwrap()
    }
}

fn apply_step(
    focus: &mut WindowedFocus,
    intent: HostFocusIntent,
    has_browser: bool,
    has_native_focus: Option<bool>,
    selected: Option<Entity>,
) -> (Option<Entity>, Option<Entity>) {
    *focus = WindowedFocus::from((*focus, intent, has_browser, has_native_focus, selected));
    (focus.pending_target.take(), focus.pending_release.take())
}

#[test]
fn transferring_a_surface_between_windows_keeps_its_native_first_responder() {
    let mut app = FocusFixture::app();
    let previous_window = app.world_mut().spawn(Window::default()).id();
    let selected_window = app.world_mut().spawn(Window::default()).id();
    let surface = app.world_mut().spawn_empty().id();
    app.update();
    let mut native_focus = Some(surface);
    let observed_focus = native_focus == Some(surface);
    let mut previous = app
        .world_mut()
        .get_mut::<WindowedFocus>(previous_window)
        .unwrap();
    apply_step(
        &mut previous,
        HostFocusIntent {
            kind: HostFocusTarget::Windowed,
            entity: Some(surface),
        },
        true,
        None,
        Some(surface),
    );
    let (_, release) = apply_step(
        &mut previous,
        HostFocusIntent::default(),
        false,
        None,
        Some(surface),
    );
    if release == native_focus {
        native_focus = None;
    }
    let mut selected = app
        .world_mut()
        .get_mut::<WindowedFocus>(selected_window)
        .unwrap();
    if let (Some(surface), _) = apply_step(
        &mut selected,
        HostFocusIntent {
            kind: HostFocusTarget::Windowed,
            entity: Some(surface),
        },
        true,
        Some(observed_focus),
        Some(surface),
    ) {
        native_focus = Some(surface);
    }
    assert_eq!(native_focus, Some(surface));
}

#[test]
fn existing_windows_keep_independent_native_focus_handoffs() {
    let mut app = App::new();
    let first = app.world_mut().spawn(Window::default()).id();
    let second = app.world_mut().spawn(Window::default()).id();
    let first_page = app.world_mut().spawn_empty().id();
    let second_page = app.world_mut().spawn_empty().id();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        HostFocusPlugin,
    ))
    .insert_non_send(Browsers::default())
    .init_resource::<ButtonInput<KeyCode>>();
    app.world_mut()
        .spawn(LocalActiveStackBundle::from(ActiveStack::default()));
    app.update();
    apply_step(
        &mut app.world_mut().get_mut::<WindowedFocus>(first).unwrap(),
        HostFocusIntent {
            kind: HostFocusTarget::LayoutView,
            entity: None,
        },
        false,
        None,
        None,
    );
    assert_eq!(
        apply_step(
            &mut app.world_mut().get_mut::<WindowedFocus>(second).unwrap(),
            HostFocusIntent {
                kind: HostFocusTarget::Windowed,
                entity: Some(second_page)
            },
            true,
            None,
            None,
        )
        .0,
        Some(second_page)
    );
    assert_eq!(
        apply_step(
            &mut app.world_mut().get_mut::<WindowedFocus>(first).unwrap(),
            HostFocusIntent {
                kind: HostFocusTarget::Windowed,
                entity: Some(first_page)
            },
            true,
            Some(true),
            None,
        )
        .0,
        Some(first_page)
    );
    assert_eq!(
        apply_step(
            &mut app.world_mut().get_mut::<WindowedFocus>(second).unwrap(),
            HostFocusIntent {
                kind: HostFocusTarget::Windowed,
                entity: Some(second_page)
            },
            true,
            Some(true),
            None,
        )
        .0,
        None
    );
}

#[test]
fn web_child_of_active_stack_intends_windowed() {
    let mut app = FocusFixture::app();
    let stack = app.world_mut().spawn_empty().id();
    let page = app.world_mut().spawn((Browser, ChildOf(stack))).id();
    FocusFixture::set_focus(&mut app, stack);
    app.update();
    assert_eq!(
        FocusFixture::intent(&app),
        HostFocusIntent {
            kind: HostFocusTarget::Windowed,
            entity: Some(page)
        }
    );
}

#[test]
fn blocked_surface_cannot_own_native_focus() {
    let mut app = FocusFixture::app();
    let stack = app.world_mut().spawn_empty().id();
    app.world_mut()
        .spawn((Browser, SurfaceBlocked, ChildOf(stack)));
    FocusFixture::set_focus(&mut app, stack);

    app.update();

    assert_eq!(FocusFixture::intent(&app), HostFocusIntent::default());
}

#[test]
fn incoming_surface_cannot_own_native_focus_before_handoff() {
    let mut app = FocusFixture::app();
    let stack = app.world_mut().spawn_empty().id();
    app.world_mut().spawn((
        Browser,
        SurfaceHandoff::from((Vec::new(), vmux_ecs::PageOpenId::new(), 0, Duration::ZERO)),
        ChildOf(stack),
    ));
    FocusFixture::set_focus(&mut app, stack);

    app.update();

    assert_eq!(FocusFixture::intent(&app), HostFocusIntent::default());
}

#[test]
fn terminal_child_of_active_stack_intends_its_own_view() {
    let mut app = FocusFixture::app();
    let stack = app.world_mut().spawn_empty().id();
    let terminal = app
        .world_mut()
        .spawn((Browser, Terminal, HostsPage, ChildOf(stack)))
        .id();
    FocusFixture::set_focus(&mut app, stack);
    app.update();
    assert_eq!(
        FocusFixture::intent(&app),
        HostFocusIntent {
            kind: HostFocusTarget::HostedPane,
            entity: Some(terminal)
        }
    );
}

#[test]
fn no_active_stack_intends_winit_host() {
    let mut app = FocusFixture::app();
    app.update();
    assert_eq!(FocusFixture::intent(&app), HostFocusIntent::default());
}

#[test]
fn overlay_publishes_keyboard_ownership_through_ecs() {
    let mut app = FocusFixture::app();
    app.world_mut().spawn((
        WindowOverlay,
        Node {
            display: Display::Flex,
            ..Default::default()
        },
        KeyboardOwner,
    ));

    app.update();

    assert_eq!(
        FocusFixture::keyboard_context(&app),
        KeyboardContext {
            page_owns_escape: true,
            text_entry_owns_keys: true,
        }
    );
}

#[test]
fn focused_terminal_keeps_escape_without_claiming_text_entry() {
    let mut app = FocusFixture::app();
    app.world_mut().spawn((Terminal, KeyboardOwner));

    app.update();

    assert_eq!(
        FocusFixture::keyboard_context(&app),
        KeyboardContext {
            page_owns_escape: true,
            text_entry_owns_keys: false,
        }
    );
}

#[test]
fn open_osr_command_bar_reclaims_winit_host_focus() {
    let mut app = FocusFixture::app();
    let stack = app.world_mut().spawn_empty().id();
    app.world_mut().spawn((Browser, ChildOf(stack)));
    app.world_mut().spawn((
        WindowOverlay,
        Node {
            display: Display::Flex,
            ..Default::default()
        },
        KeyboardOwner,
    ));
    FocusFixture::set_focus(&mut app, stack);
    app.update();
    assert_eq!(FocusFixture::intent(&app), HostFocusIntent::default());
}

#[test]
fn open_windowed_command_bar_takes_native_focus() {
    let mut app = FocusFixture::app();
    let stack = app.world_mut().spawn_empty().id();
    app.world_mut().spawn((Browser, ChildOf(stack)));
    let modal = app
        .world_mut()
        .spawn((
            WindowOverlay,
            Node {
                display: Display::Flex,
                ..Default::default()
            },
            KeyboardOwner,
            WebviewWindowed,
        ))
        .id();
    FocusFixture::set_focus(&mut app, stack);

    app.update();

    assert_eq!(
        FocusFixture::intent(&app),
        HostFocusIntent {
            kind: HostFocusTarget::Windowed,
            entity: Some(modal)
        }
    );
}

#[test]
fn revealing_windowed_command_bar_keeps_focus_off_the_page() {
    let mut app = FocusFixture::app();
    let stack = app.world_mut().spawn_empty().id();
    app.world_mut().spawn((Browser, ChildOf(stack)));
    let modal = app
        .world_mut()
        .spawn((
            WindowOverlay,
            Node {
                display: Display::Flex,
                ..Default::default()
            },
            Visibility::Hidden,
            KeyboardOwner,
            WebviewWindowed,
        ))
        .id();
    FocusFixture::set_focus(&mut app, stack);

    app.update();

    assert_eq!(
        FocusFixture::intent(&app),
        HostFocusIntent {
            kind: HostFocusTarget::Windowed,
            entity: Some(modal)
        }
    );
}

#[test]
fn revealing_osr_command_bar_keeps_focus_off_the_page() {
    let mut app = FocusFixture::app();
    let stack = app.world_mut().spawn_empty().id();
    app.world_mut().spawn((Browser, ChildOf(stack)));
    app.world_mut().spawn((
        WindowOverlay,
        Node {
            display: Display::Flex,
            ..Default::default()
        },
        Visibility::Hidden,
        KeyboardOwner,
    ));
    FocusFixture::set_focus(&mut app, stack);

    app.update();

    assert_eq!(FocusFixture::intent(&app), HostFocusIntent::default());
}

#[test]
fn bookmark_text_input_gives_the_caret_to_the_layout_view() {
    let mut app = FocusFixture::app();
    let stack = app.world_mut().spawn_empty().id();
    app.world_mut().spawn((Browser, ChildOf(stack)));
    app.world_mut().spawn((LayoutCef, BookmarkTextInputActive));
    FocusFixture::set_focus(&mut app, stack);
    app.update();
    assert_eq!(
        FocusFixture::intent(&app),
        HostFocusIntent {
            kind: HostFocusTarget::LayoutView,
            entity: None
        }
    );
}

#[test]
fn bookmark_context_menu_gives_the_caret_to_the_layout_view() {
    let mut app = FocusFixture::app();
    let stack = app.world_mut().spawn_empty().id();
    app.world_mut().spawn((Browser, ChildOf(stack)));
    app.world_mut()
        .spawn((LayoutCef, BookmarkContextMenuActive));
    FocusFixture::set_focus(&mut app, stack);
    app.update();
    assert_eq!(
        FocusFixture::intent(&app),
        HostFocusIntent {
            kind: HostFocusTarget::LayoutView,
            entity: None
        }
    );
}

#[test]
fn an_overlay_the_layout_page_draws_leaves_the_caret_with_the_layout_view() {
    let mut app = FocusFixture::app();
    let stack = app.world_mut().spawn_empty().id();
    app.world_mut().spawn((Browser, ChildOf(stack)));
    app.world_mut().spawn((LayoutCef, CommandBarPanelActive));
    app.world_mut().spawn((
        WindowOverlay,
        Node::default(),
        Visibility::Hidden,
        WebviewWindowed,
        OverlayShownInline,
    ));
    FocusFixture::set_focus(&mut app, stack);
    app.update();

    assert_eq!(
        FocusFixture::intent(&app),
        HostFocusIntent {
            kind: HostFocusTarget::LayoutView,
            entity: None
        },
        "focusing the overlay's own webview takes the responder off the surface showing the field"
    );
}

#[test]
fn windowed_focus_target_focuses_available_target_once() {
    let webview = Entity::from_bits(1);
    let mut focus = WindowedFocus {
        surface: None,
        ..Default::default()
    };

    assert_eq!(
        apply_step(
            &mut focus,
            HostFocusIntent {
                kind: HostFocusTarget::Windowed,
                entity: Some(webview)
            },
            true,
            None,
            None
        )
        .0,
        Some(webview)
    );
    assert_eq!(focus.surface, Some(webview));
    assert_eq!(
        apply_step(
            &mut focus,
            HostFocusIntent {
                kind: HostFocusTarget::Windowed,
                entity: Some(webview)
            },
            true,
            None,
            None
        )
        .0,
        None
    );
    assert_eq!(focus.surface, Some(webview));
}

#[test]
fn windowed_focus_target_refocuses_after_browser_reappears() {
    let webview = Entity::from_bits(1);
    let mut focus = WindowedFocus {
        surface: None,
        ..Default::default()
    };

    assert_eq!(
        apply_step(
            &mut focus,
            HostFocusIntent {
                kind: HostFocusTarget::Windowed,
                entity: Some(webview)
            },
            true,
            None,
            None
        )
        .0,
        Some(webview)
    );
    assert_eq!(
        apply_step(
            &mut focus,
            HostFocusIntent {
                kind: HostFocusTarget::Windowed,
                entity: Some(webview)
            },
            false,
            None,
            None
        )
        .0,
        None
    );
    assert_eq!(focus.surface, None);
    assert_eq!(
        apply_step(
            &mut focus,
            HostFocusIntent {
                kind: HostFocusTarget::Windowed,
                entity: Some(webview)
            },
            true,
            None,
            None
        )
        .0,
        Some(webview)
    );
}

#[test]
fn windowed_focus_target_recovers_lost_native_focus() {
    let webview = Entity::from_bits(1);
    let mut focus = WindowedFocus {
        surface: Some(webview),
        ..Default::default()
    };

    assert_eq!(
        apply_step(
            &mut focus,
            HostFocusIntent {
                kind: HostFocusTarget::Windowed,
                entity: Some(webview)
            },
            true,
            Some(false),
            None
        )
        .0,
        Some(webview)
    );
}

#[test]
fn windowed_focus_target_preserves_held_native_focus() {
    let webview = Entity::from_bits(1);
    let mut focus = WindowedFocus {
        surface: Some(webview),
        ..Default::default()
    };

    assert_eq!(
        apply_step(
            &mut focus,
            HostFocusIntent {
                kind: HostFocusTarget::Windowed,
                entity: Some(webview)
            },
            true,
            Some(true),
            None
        )
        .0,
        None
    );
}

#[test]
fn windowed_focus_target_focuses_changed_target() {
    let previous = Entity::from_bits(1);
    let next = Entity::from_bits(2);
    let mut focus = WindowedFocus {
        surface: Some(previous),
        ..Default::default()
    };

    assert_eq!(
        apply_step(
            &mut focus,
            HostFocusIntent {
                kind: HostFocusTarget::Windowed,
                entity: Some(next)
            },
            true,
            Some(false),
            None
        )
        .0,
        Some(next)
    );
    assert_eq!(focus.surface, Some(next));
}

#[test]
fn leaving_the_layout_view_refocuses_the_pane_despite_cef_claiming_focus() {
    let webview = Entity::from_bits(1);
    let mut focus = WindowedFocus {
        surface: Some(webview),
        ..Default::default()
    };
    focus.layout_view = true;

    assert_eq!(
        apply_step(
            &mut focus,
            HostFocusIntent {
                kind: HostFocusTarget::Windowed,
                entity: Some(webview)
            },
            true,
            Some(true),
            None
        )
        .0,
        Some(webview)
    );
}

#[test]
fn windowed_focus_target_clears_cache_for_winit_host() {
    let mut focus = WindowedFocus {
        surface: Some(Entity::from_bits(1)),
        ..Default::default()
    };

    assert_eq!(
        apply_step(&mut focus, HostFocusIntent::default(), false, None, None).0,
        None
    );
    assert_eq!(focus.surface, None);
}

#[test]
fn windowed_focus_target_clears_cache_when_unmanaged() {
    let mut focus = WindowedFocus {
        surface: Some(Entity::from_bits(1)),
        ..Default::default()
    };

    assert_eq!(
        apply_step(&mut focus, HostFocusIntent::default(), false, None, None).0,
        None
    );
    assert_eq!(focus.surface, None);
}
