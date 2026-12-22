use bevy::ecs::relationship::Relationship;
use bevy::ecs::system::Commands;
use bevy::prelude::*;
use bevy_cef::prelude::{Browsers, HostWindow, WebviewWindowed};
use vmux_ecs::overlay::{Overlay, OverlayState, WindowOverlay};
use vmux_ecs::terminal::Terminal;
use vmux_ecs::{IngressSet, KeyboardOwner, PipelinePlugin};
use vmux_input::KeyboardContext;
use vmux_layout::Header;
use vmux_layout::side_sheet::SideSheet;
use vmux_layout::stack::FocusedStack;

use crate::Browser;
use crate::platform::{BrowserPlatform, Host};
use vmux_flex::prelude::*;

pub(crate) struct HostFocusPlugin;

impl bevy::prelude::Plugin for HostFocusPlugin {
    fn build(&self, app: &mut bevy::prelude::App) {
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
            );
        Host::install_host_focus(app);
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
    overlay: Overlay,
    mut context: Single<&mut KeyboardContext>,
) {
    let overlay_owns_input = overlay.owns_input();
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
    kind: HostFocusTarget,
    entity: Option<Entity>,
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

pub trait HostFocusQuery {
    fn kind(&self) -> HostFocusTarget;
    fn windowed_entity(&self) -> Option<Entity>;
    fn hosted_pane_entity(&self) -> Option<Entity>;
    fn is_winit_host(&self) -> bool;
    fn is_layout_view(&self) -> bool;
}

impl HostFocusQuery for HostFocusIntent {
    fn kind(&self) -> HostFocusTarget {
        self.kind
    }

    fn windowed_entity(&self) -> Option<Entity> {
        (self.kind == HostFocusTarget::Windowed)
            .then_some(self.entity)
            .flatten()
    }

    fn hosted_pane_entity(&self) -> Option<Entity> {
        (self.kind == HostFocusTarget::HostedPane)
            .then_some(self.entity)
            .flatten()
    }

    fn is_winit_host(&self) -> bool {
        self.kind == HostFocusTarget::WinitHost
    }

    fn is_layout_view(&self) -> bool {
        self.kind == HostFocusTarget::LayoutView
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
            Without<vmux_layout::hosted_page::SurfaceHandoff>,
            Without<vmux_layout::hosted_page::SurfaceBlocked>,
        ),
    >,
    modal_q: Query<
        (
            Entity,
            &Node,
            Option<&Visibility>,
            Has<KeyboardOwner>,
            Has<WebviewWindowed>,
            Has<vmux_ecs::overlay::OverlayShownInline>,
            Option<&HostWindow>,
        ),
        With<WindowOverlay>,
    >,
    layout_keyboard_q: Query<(Entity, Option<&HostWindow>), crate::present::LayoutKeyboardHost>,
    focused_window: vmux_layout::window::FocusedWindow,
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
    windows: Query<Entity, (With<bevy::prelude::Window>, Without<WindowedFocus>)>,
    mut commands: bevy::prelude::Commands,
) {
    for window in &windows {
        commands.entity(window).insert(WindowedFocus::default());
    }
}

trait WindowedFocusState {
    fn release(&self, previous: Option<Entity>, selected: Option<Entity>) -> Option<Entity>;
    fn target(
        &mut self,
        intent: HostFocusIntent,
        has_browser: bool,
        has_native_focus: Option<bool>,
    ) -> Option<Entity>;
}

impl WindowedFocusState for WindowedFocus {
    fn release(&self, previous: Option<Entity>, selected: Option<Entity>) -> Option<Entity> {
        if self.surface == previous || previous == selected {
            return None;
        }
        previous
    }

    fn target(
        &mut self,
        intent: HostFocusIntent,
        has_browser: bool,
        has_native_focus: Option<bool>,
    ) -> Option<Entity> {
        let reclaiming = self.layout_view && !intent.is_layout_view();
        self.layout_view = intent.is_layout_view();
        match intent.windowed_entity() {
            Some(webview) if has_browser => {
                let should_focus = reclaiming
                    || has_native_focus
                        .map(|has_focus| !has_focus)
                        .unwrap_or(self.surface != Some(webview));
                self.surface = Some(webview);
                should_focus.then_some(webview)
            }
            _ => {
                self.surface = None;
                None
            }
        }
    }
}

fn apply_windowed(
    intent: Single<&HostFocusIntent>,
    browsers: NonSend<Browsers>,
    focused_window: vmux_layout::window::FocusedWindow,
    mut windows: Query<(Entity, &mut WindowedFocus), With<bevy::prelude::Window>>,
) {
    let intent = **intent;
    let (has_browser, has_native_focus) = match intent.windowed_entity() {
        Some(webview) => (
            browsers.has_browser(webview),
            browsers.windowed_has_native_focus(&webview),
        ),
        None => (false, None),
    };
    let active_window = focused_window.entity();
    let selected = match intent.windowed_entity() {
        Some(surface) if active_window.is_some() && has_browser => Some(surface),
        _ => None,
    };
    let mut focus_target = None;
    for (window, mut focus) in &mut windows {
        let previous = focus.surface;
        let target = if Some(window) == active_window {
            focus.target(intent, has_browser, has_native_focus)
        } else {
            focus.target(HostFocusIntent::winit_host(), false, None)
        };
        if let Some(previous) = focus.release(previous, selected) {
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
