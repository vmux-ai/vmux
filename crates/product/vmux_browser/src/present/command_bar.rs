use super::frame::{CommandBarWindowedOpen, WindowedFrameRect};
use crate::host::CommandBarRoute;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use bevy_math::prelude::*;
use bevy_window::prelude::*;
use vmux_cef::prelude::{Browsers, set_windowed_corner_radius, set_windowed_frame};
use vmux_contract::command_bar::CommandBarNativeSize;
use vmux_flex::prelude::{Display, Visibility};
use vmux_page::webview::WindowedPageFrames;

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

    #[cfg(test)]
    pub(super) fn publish_route(
        route: &mut CommandBarRoute,
        owns_input: bool,
        frame: Option<Self>,
        scale: f32,
    ) {
        *route = CommandBarRoute::from((&*route, owns_input, frame, scale));
    }

    #[cfg(test)]
    pub(super) fn compute(
        window_width_px: f32,
        window_height_px: f32,
        scale: f32,
        measured_size: Option<Vec2>,
        bounds: Option<WindowedFrameRect>,
    ) -> Option<Self> {
        Self::try_from((
            window_width_px,
            window_height_px,
            scale,
            measured_size,
            bounds,
        ))
        .ok()
    }
}

impl From<(&CommandBarRoute, bool, Option<CommandBarWindowedFrame>, f32)> for CommandBarRoute {
    fn from(
        (route, owns_input, frame, scale): (
            &CommandBarRoute,
            bool,
            Option<CommandBarWindowedFrame>,
            f32,
        ),
    ) -> Self {
        Self {
            generation: route.generation.wrapping_add(1),
            owns_input,
            frame,
            scale,
        }
    }
}

impl TryFrom<(f32, f32, f32, Option<Vec2>, Option<WindowedFrameRect>)> for CommandBarWindowedFrame {
    type Error = ();

    fn try_from(
        (window_width_px, window_height_px, scale, measured_size, bounds): (
            f32,
            f32,
            f32,
            Option<Vec2>,
            Option<WindowedFrameRect>,
        ),
    ) -> Result<Self, Self::Error> {
        if !window_width_px.is_finite()
            || !window_height_px.is_finite()
            || !scale.is_finite()
            || window_width_px <= 0.0
            || window_height_px <= 0.0
            || scale <= 0.0
        {
            return Err(());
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

        Ok(Self {
            left_px: box_x * scale,
            top_px: top * scale,
            width_px: box_w * scale,
            height_px: box_h * scale,
        })
    }
}

#[derive(SystemParam)]
pub(super) struct CommandBarWindowedSync<'w, 's> {
    pub(super) browsers: NonSend<'w, Browsers>,
    frames: Query<'w, 's, &'static WindowedPageFrames>,
    route: Query<'w, 's, &'static mut CommandBarRoute>,
    commands: Commands<'w, 's>,
}

impl CommandBarWindowedSync<'_, '_> {
    pub(super) fn publish_route(
        &mut self,
        owns_input: bool,
        frame: Option<CommandBarWindowedFrame>,
        scale: f32,
    ) {
        if let Ok(mut route) = self.route.single_mut() {
            *route = CommandBarRoute::from((&*route, owns_input, frame, scale));
        }
    }

    pub(super) fn set_open(&mut self, entity: Entity, was_open: bool, open: bool) {
        if open && !was_open {
            self.commands.entity(entity).insert(CommandBarWindowedOpen);
        } else if !open && was_open {
            self.commands
                .entity(entity)
                .remove::<CommandBarWindowedOpen>();
        }
    }

    pub(super) fn sync_view(
        &mut self,
        entity: Entity,
        window: &Window,
        scale: f32,
        (owns_input, render_hidden, was_open, size_changed): (bool, bool, bool, bool),
        native_size: Option<&CommandBarNativeSize>,
    ) {
        let measured = native_size.map(|size| Vec2::new(size.shell_width, size.shell_height));
        let bounds = self
            .frames
            .iter()
            .next()
            .and_then(|frames| Option::<WindowedFrameRect>::from(&frames.0));
        let Ok(frame) = CommandBarWindowedFrame::try_from((
            window.resolution.physical_width() as f32,
            window.resolution.physical_height() as f32,
            scale,
            measured,
            bounds,
        )) else {
            self.publish_route(owns_input, None, scale);
            self.browsers.set_windowed_hidden(&entity, true);
            return;
        };
        if render_hidden {
            self.publish_route(owns_input, None, scale);
            if !owns_input {
                self.browsers.set_windowed_focus(&entity, false);
            }
            self.browsers.resize(
                &entity,
                Vec2::new(frame.width_px / scale, frame.height_px / scale),
                scale,
            );
            set_windowed_frame(
                &self.browsers,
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
        self.publish_route(owns_input, Some(frame), scale);
        set_windowed_frame(
            &self.browsers,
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
        set_windowed_corner_radius(
            &self.browsers,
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
