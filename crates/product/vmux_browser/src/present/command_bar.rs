use super::frame::{CommandBarWindowedOpen, WindowedFrameRect};
use crate::host::{CommandBarRoute, NATIVE_COMMAND_BAR_ROUTE};
#[cfg(target_os = "macos")]
use crate::native_bridge::CommandBarPointerEvent;
use crate::native_bridge::NativeBridge;
use bevy::prelude::*;
use bevy_cef::prelude::{Browsers, HostWindow, WebviewWindowed};
use vmux_command::{CommandBar, CommandBarNativeSize};
use vmux_ecs::KeyboardOwner;
use vmux_ecs::overlay::{OverlayState, WindowOverlay};
use vmux_flex::prelude::{Display, Node, Visibility};

pub(super) struct CommandBarPresentationPlugin;

impl Plugin for CommandBarPresentationPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PostUpdate,
            (sync_windowed, flush_pointer)
                .chain()
                .in_set(crate::BrowserSystemSet::SyncWindowedCommandBar),
        );
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CommandBarWindowedFrame {
    pub(crate) left_px: f32,
    pub(crate) top_px: f32,
    pub(crate) width_px: f32,
    pub(crate) height_px: f32,
}

impl CommandBarWindowedFrame {
    const NATIVE_RADIUS_PX: f32 = 16.0;
    const MARGIN: f32 = 16.0;
    const MAX_W: f32 = 576.0;
    const MIN_W: f32 = 240.0;
    const MIN_H: f32 = 56.0;
    const FALLBACK_H: f32 = 360.0;

    pub(super) fn should_render_hidden(display: Display, visibility: Visibility) -> bool {
        display != Display::None && visibility == Visibility::Hidden
    }

    pub(super) fn publish_route(owns_input: bool, frame: Option<Self>, scale: f32) {
        let mut stored = NATIVE_COMMAND_BAR_ROUTE
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let generation = stored.generation.wrapping_add(1);
        *stored = CommandBarRoute {
            generation,
            owns_input,
            frame,
            scale,
        };
    }

    pub(super) fn compute(
        window_width_px: f32,
        window_height_px: f32,
        scale: f32,
        measured_size: Option<Vec2>,
        bounds: Option<WindowedFrameRect>,
    ) -> Option<Self> {
        if !window_width_px.is_finite()
            || !window_height_px.is_finite()
            || !scale.is_finite()
            || window_width_px <= 0.0
            || window_height_px <= 0.0
            || scale <= 0.0
        {
            return None;
        }
        let window_bounds = WindowedFrameRect {
            left: 0.0,
            top: 0.0,
            width: window_width_px,
            height: window_height_px,
        };
        let bounds = bounds.unwrap_or(window_bounds);
        let area_left = bounds.left / scale;
        let area_top = bounds.top / scale;
        let area_w = bounds.width / scale;
        let area_h = bounds.height / scale;
        let top = area_top + area_h * 0.15;
        let available_w = (area_w - Self::MARGIN * 2.0).max(1.0);
        let min_w = Self::MIN_W.min(available_w);
        let box_w = available_w.min(Self::MAX_W).max(min_w);
        let available_h = (area_top + area_h - top - Self::MARGIN).max(1.0);
        let min_h = Self::MIN_H.min(available_h);
        let measured_h = measured_size
            .map(|size| size.y)
            .filter(|height| height.is_finite() && *height > 0.0)
            .unwrap_or(Self::FALLBACK_H);
        let box_h = measured_h.min(available_h).max(min_h);
        let box_x = area_left + ((area_w - box_w) * 0.5).max(0.0);

        Some(Self {
            left_px: box_x * scale,
            top_px: top * scale,
            width_px: box_w * scale,
            height_px: box_h * scale,
        })
    }
}

#[derive(bevy::ecs::system::SystemParam)]
struct CommandBarWindowedSync<'w, 's> {
    browsers: NonSend<'w, Browsers>,
    commands: Commands<'w, 's>,
}

impl CommandBarWindowedSync<'_, '_> {
    fn set_open(&mut self, entity: Entity, was_open: bool, open: bool) {
        if open && !was_open {
            self.commands.entity(entity).insert(CommandBarWindowedOpen);
        } else if !open && was_open {
            self.commands
                .entity(entity)
                .remove::<CommandBarWindowedOpen>();
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn sync_view(
        &mut self,
        entity: Entity,
        window: &Window,
        scale: f32,
        owns_input: bool,
        render_hidden: bool,
        was_open: bool,
        native_size: Option<&CommandBarNativeSize>,
        size_changed: bool,
    ) {
        let measured = native_size.map(|size| Vec2::new(size.shell_width, size.shell_height));
        let Some(frame) = CommandBarWindowedFrame::compute(
            window.resolution.physical_width() as f32,
            window.resolution.physical_height() as f32,
            scale,
            measured,
            NativeBridge::windowed_page_bounds(),
        ) else {
            CommandBarWindowedFrame::publish_route(owns_input, None, scale);
            self.browsers.set_windowed_hidden(&entity, true);
            return;
        };
        if render_hidden {
            CommandBarWindowedFrame::publish_route(owns_input, None, scale);
            if !owns_input {
                self.browsers.set_windowed_focus(&entity, false);
            }
            self.browsers.resize(
                &entity,
                Vec2::new(frame.width_px / scale, frame.height_px / scale),
                scale,
            );
            self.browsers.set_windowed_frame(
                &entity,
                -frame.width_px - 16.0 * scale,
                -frame.height_px - 16.0 * scale,
                frame.width_px,
                frame.height_px,
                scale,
            );
            self.browsers.set_windowed_hidden(&entity, false);
            self.set_open(entity, was_open, false);
            return;
        }
        CommandBarWindowedFrame::publish_route(owns_input, Some(frame), scale);
        self.browsers.set_windowed_frame(
            &entity,
            frame.left_px,
            frame.top_px,
            frame.width_px,
            frame.height_px,
            scale,
        );
        self.browsers.resize(
            &entity,
            Vec2::new(frame.width_px / scale, frame.height_px / scale),
            scale,
        );
        self.browsers.set_windowed_corner_radius(
            &entity,
            CommandBarWindowedFrame::NATIVE_RADIUS_PX * scale,
            scale,
            true,
        );
        self.browsers.set_windowed_hidden(&entity, false);
        self.browsers.raise_windowed_to_front(&entity);
        self.browsers.set_windowed_focus(&entity, true);
        if !was_open || size_changed {
            self.browsers.nudge_windowed_repaint(&entity);
            self.set_open(entity, was_open, true);
        }
    }
}

#[allow(clippy::type_complexity)]
fn sync_windowed(
    mut sync: CommandBarWindowedSync,
    modal_q: Query<
        (
            Entity,
            &Node,
            &Visibility,
            Has<KeyboardOwner>,
            Has<WebviewWindowed>,
            Has<vmux_ecs::overlay::OverlayShownInline>,
            Has<CommandBarWindowedOpen>,
            Option<&HostWindow>,
            Option<&CommandBarNativeSize>,
        ),
        (With<WindowOverlay>, With<CommandBar>),
    >,
    native_size_changed: Query<(), Changed<CommandBarNativeSize>>,
    windows: Query<&Window>,
    focused_window: vmux_layout::window::FocusedWindow,
) {
    let Ok((
        entity,
        node,
        visibility,
        has_keyboard_target,
        is_windowed,
        shown_inline,
        was_open,
        host_window,
        native_size,
    )) = modal_q.single()
    else {
        CommandBarWindowedFrame::publish_route(false, None, 1.0);
        return;
    };
    if shown_inline {
        CommandBarWindowedFrame::publish_route(false, None, 1.0);
        if is_windowed {
            sync.browsers.set_windowed_focus(&entity, false);
            sync.browsers.set_windowed_hidden(&entity, true);
        }
        sync.set_open(entity, was_open, false);
        return;
    }
    let state = OverlayState::resolve(node.display, *visibility, has_keyboard_target, shown_inline);
    let open = state.is_shown();
    let owns_input = state.owns_input();
    let render_hidden = CommandBarWindowedFrame::should_render_hidden(node.display, *visibility);
    if !open && !render_hidden {
        CommandBarWindowedFrame::publish_route(owns_input, None, 1.0);
        if is_windowed {
            sync.browsers.set_windowed_focus(&entity, false);
            sync.browsers.set_windowed_hidden(&entity, true);
        }
        sync.set_open(entity, was_open, false);
        return;
    }
    if !sync.browsers.has_browser(entity) {
        CommandBarWindowedFrame::publish_route(owns_input, None, 1.0);
        return;
    }
    let window_entity = host_window.map(|h| h.0).or(focused_window.entity());
    let Some(window) = window_entity.and_then(|entity| windows.get(entity).ok()) else {
        CommandBarWindowedFrame::publish_route(owns_input, None, 1.0);
        if is_windowed {
            sync.browsers.set_windowed_hidden(&entity, true);
        }
        return;
    };
    let scale = window.resolution.scale_factor();
    if !is_windowed {
        let frame = open
            .then_some(native_size)
            .flatten()
            .map(|size| CommandBarWindowedFrame {
                left_px: size.shell_left * scale,
                top_px: size.shell_top * scale,
                width_px: size.shell_width * scale,
                height_px: size.shell_height * scale,
            });
        CommandBarWindowedFrame::publish_route(owns_input, frame, scale);
        sync.set_open(entity, was_open, open);
        return;
    }
    sync.sync_view(
        entity,
        window,
        scale,
        owns_input,
        render_hidden,
        was_open,
        native_size,
        native_size_changed.contains(entity),
    );
}

fn flush_pointer(
    #[cfg(target_os = "macos")] browsers: NonSend<Browsers>,
    #[cfg(target_os = "macos")] modal_q: Query<
        Entity,
        (With<WindowOverlay>, With<WebviewWindowed>, With<CommandBar>),
    >,
) {
    #[cfg(target_os = "macos")]
    {
        let Ok(entity) = modal_q.single() else {
            return;
        };
        for event in NativeBridge::drain_command_bar_pointer_events() {
            match event {
                CommandBarPointerEvent::Move { position, buttons } => {
                    browsers.send_native_mouse_move(&entity, buttons, position, false);
                }
                CommandBarPointerEvent::Button {
                    position,
                    button,
                    released,
                } => {
                    bevy::log::info!(
                        ?entity,
                        ?position,
                        ?button,
                        released,
                        "command bar native pointer forwarded"
                    );
                    browsers.send_mouse_click(&entity, position, button, released);
                }
            }
        }
    }
}
