use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use bevy_ecs::system::Commands;
use bevy_window::prelude::*;
use vmux_cef::prelude::{Browsers, HostWindow, WebviewWindowed, windowed_has_native_focus};
use vmux_contract::layout::stack::FocusedStack;
use vmux_contract::layout::surface::{SurfaceBlocked, SurfaceHandoff};
use vmux_contract::layout::window::FocusedWindow;
use vmux_contract::layout::{Header, SideSheet};
use vmux_contract::overlay::{OverlayShownInline, OverlayState, WindowOverlay};
use vmux_contract::terminal::Terminal;
use vmux_ecs::input::KeyboardContext;
use vmux_ecs::{IngressSet, KeyboardOwner, PipelinePlugin};

use crate::Browser;
use crate::platform::HostFocusPlatformPlugin;
use vmux_flex::prelude::*;

pub(crate) struct HostFocusPlugin;

impl Plugin for HostFocusPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(PipelinePlugin)
            .add_systems(Startup, spawn)
            .add_systems(
                PreUpdate,
                sync_keyboard_context.in_set(IngressSet::UiIpcDispatch),
            )
            .add_systems(
                PostUpdate,
                (initialize, compute_intent, apply_windowed)
                    .chain()
                    .in_set(crate::BrowserSystemSet::HostFocusApplied)
                    .after(crate::BrowserSystemSet::SyncWindowedFrames)
                    .after(crate::BrowserSystemSet::SyncWindowedCommandBar)
                    .after(crate::BrowserOverlaySet),
            )
            .add_plugins(HostFocusPlatformPlugin);
    }
}

fn spawn(mut commands: Commands) {
    commands.spawn((
        Name::new("Host focus"),
        HostFocusIntent::default(),
        KeyboardContext::default(),
    ));
}

fn sync_keyboard_context(
    terminal_focus_q: Query<(), (With<Terminal>, With<KeyboardOwner>)>,
    overlay_surfaces: Query<
        (
            &Node,
            &Visibility,
            Has<KeyboardOwner>,
            Has<OverlayShownInline>,
        ),
        With<WindowOverlay>,
    >,
    mut context: Single<&mut KeyboardContext>,
) {
    let overlay_owns_input = OverlayState::from_surfaces(overlay_surfaces.iter()).owns_input();
    **context = KeyboardContext {
        page_owns_escape: !terminal_focus_q.is_empty() || overlay_owns_input,
        text_entry_owns_keys: overlay_owns_input,
    };
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostFocusTarget {
    Windowed,
    LayoutView,
    HostedPane,
    #[default]
    WinitHost,
}

#[derive(Component, Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct HostFocusIntent {
    pub kind: HostFocusTarget,
    pub entity: Option<Entity>,
}

impl HostFocusIntent {
    pub fn windowed(entity: Entity) -> Self {
        Self {
            kind: HostFocusTarget::Windowed,
            entity: Some(entity),
        }
    }

    pub fn hosted_pane(entity: Entity) -> Self {
        Self {
            kind: HostFocusTarget::HostedPane,
            entity: Some(entity),
        }
    }

    pub fn layout_view() -> Self {
        Self {
            kind: HostFocusTarget::LayoutView,
            entity: None,
        }
    }

    pub fn winit_host() -> Self {
        Self {
            kind: HostFocusTarget::WinitHost,
            entity: None,
        }
    }

    fn for_active(active_webview: Option<Entity>, is_hosted: bool) -> Self {
        match active_webview {
            Some(webview) if is_hosted => Self::hosted_pane(webview),
            Some(webview) => Self::windowed(webview),
            None => Self::winit_host(),
        }
    }
}

fn compute_intent(
    focus: FocusedStack,
    child_of_q: Query<&ChildOf>,
    content_q: Query<
        Entity,
        (
            With<Browser>,
            Without<Header>,
            Without<SideSheet>,
            Without<SurfaceHandoff>,
            Without<SurfaceBlocked>,
        ),
    >,
    modal_q: Query<
        (
            Entity,
            &Node,
            Option<&Visibility>,
            Has<KeyboardOwner>,
            Has<WebviewWindowed>,
            Has<OverlayShownInline>,
            Option<&HostWindow>,
        ),
        With<WindowOverlay>,
    >,
    layout_keyboard_q: Query<(Entity, Option<&HostWindow>), crate::present::LayoutKeyboardHost>,
    focused_window: FocusedWindow,
    hosted: Query<(), With<vmux_ecs::page::HostsPage>>,
    mut intent: Single<&mut HostFocusIntent>,
) {
    let next = if let Some((modal, windowed, shown_inline)) = modal_q.iter().find_map(
        |(entity, node, visibility, keyboard_target, windowed, shown_inline, host)| {
            if host.is_some_and(|host| Some(host.0) != focused_window.entity()) {
                return None;
            }
            OverlayState::resolve(
                node.display,
                visibility.copied().unwrap_or_default(),
                keyboard_target,
                shown_inline,
            )
            .owns_input()
            .then_some((entity, windowed, shown_inline))
        },
    ) {
        if shown_inline {
            HostFocusIntent::layout_view()
        } else if windowed {
            HostFocusIntent::windowed(modal)
        } else {
            HostFocusIntent::winit_host()
        }
    } else if layout_keyboard_q.iter().any(|(_, host)| match host {
        Some(host) => focused_window
            .entity()
            .is_none_or(|focused| focused == host.0),
        None => true,
    }) {
        HostFocusIntent::layout_view()
    } else {
        let active = focus.stack.and_then(|stack| {
            content_q.iter().find(|&webview| {
                child_of_q
                    .get(webview)
                    .map(|child_of| child_of.get() == stack)
                    .unwrap_or(false)
            })
        });
        let is_hosted = active.is_some_and(|webview| hosted.contains(webview));
        HostFocusIntent::for_active(active, is_hosted)
    };
    if **intent != next {
        **intent = next;
    }
}

#[derive(Component, Default)]
struct WindowedFocus {
    surface: Option<Entity>,
    layout_view: bool,
}

fn initialize(
    windows: Populated<Entity, (With<Window>, Without<WindowedFocus>)>,
    mut commands: Commands,
) {
    for window in &windows {
        commands.entity(window).insert(WindowedFocus::default());
    }
}

#[derive(bevy_ecs::system::SystemParam)]
struct WindowedFocusPlan<'w, 's> {
    intent: Single<'w, 's, &'static HostFocusIntent>,
    focused_window: FocusedWindow<'w, 's>,
    windows: Query<'w, 's, (Entity, &'static mut WindowedFocus), With<Window>>,
}

impl WindowedFocusPlan<'_, '_> {
    fn step(
        focus: &mut WindowedFocus,
        intent: HostFocusIntent,
        has_browser: bool,
        has_native_focus: Option<bool>,
        selected: Option<Entity>,
    ) -> (Option<Entity>, Option<Entity>) {
        let previous = focus.surface;
        let is_layout_view = intent.kind == HostFocusTarget::LayoutView;
        let reclaiming = focus.layout_view && !is_layout_view;
        focus.layout_view = is_layout_view;
        let windowed = (intent.kind == HostFocusTarget::Windowed)
            .then_some(intent.entity)
            .flatten();
        let target = match windowed {
            Some(webview) if has_browser => {
                let should_focus = reclaiming
                    || has_native_focus
                        .map(|has_focus| !has_focus)
                        .unwrap_or(focus.surface != Some(webview));
                focus.surface = Some(webview);
                should_focus.then_some(webview)
            }
            _ => {
                focus.surface = None;
                None
            }
        };
        let release = if focus.surface == previous || previous == selected {
            None
        } else {
            previous
        };
        (target, release)
    }
}

fn apply_windowed(mut plan: WindowedFocusPlan, browsers: NonSend<Browsers>) {
    let intent = **plan.intent;
    let windowed = (intent.kind == HostFocusTarget::Windowed)
        .then_some(intent.entity)
        .flatten();
    let (has_browser, has_native_focus) = match windowed {
        Some(webview) => (
            browsers.has_browser(webview),
            windowed_has_native_focus(&browsers, &webview),
        ),
        None => (false, None),
    };
    let active_window = plan.focused_window.entity();
    let selected = match windowed {
        Some(surface) if active_window.is_some() && has_browser => Some(surface),
        _ => None,
    };
    let mut focus_target = None;
    for (window, mut focus) in &mut plan.windows {
        let (target, release) = if Some(window) == active_window {
            WindowedFocusPlan::step(&mut focus, intent, has_browser, has_native_focus, selected)
        } else {
            WindowedFocusPlan::step(
                &mut focus,
                HostFocusIntent::winit_host(),
                false,
                None,
                selected,
            )
        };
        if let Some(previous) = release {
            browsers.set_windowed_focus(&previous, false);
        }
        if let Some(webview) = target {
            focus_target = Some(webview);
        }
    }
    if let Some(webview) = focus_target {
        browsers.set_windowed_focus(&webview, true);
    }
}

#[cfg(test)]
mod tests;
