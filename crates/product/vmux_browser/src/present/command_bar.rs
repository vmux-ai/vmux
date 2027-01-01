use super::frame::{CommandBarWindowedOpen, WindowedFrameRect};
use crate::host::CommandBarRoute;
use bevy_ecs::prelude::*;
use bevy_math::prelude::*;
use vmux_cef::prelude::{
    Browsers, nudge_windowed_repaint, raise_windowed_to_front, resize_browser,
    set_windowed_corner_radius, set_windowed_focus, set_windowed_frame, set_windowed_hidden,
};
use vmux_contract::command_bar::CommandBarNativeSize;
use vmux_page::webview::WindowedPageFrames;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CommandBarWindowedFrame {
    pub(crate) left_px: f32,
    pub(crate) top_px: f32,
    pub(crate) width_px: f32,
    pub(crate) height_px: f32,
}

impl CommandBarWindowedFrame {
    pub(super) const NATIVE_RADIUS_PX: f32 = 16.0;
    const MARGIN: f32 = 16.0;
    const MAX_W: f32 = 576.0;
    const MIN_W: f32 = 240.0;
    const MIN_H: f32 = 56.0;
    const FALLBACK_H: f32 = 360.0;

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

impl From<(&CommandBarNativeSize, f32)> for CommandBarWindowedFrame {
    fn from((s, scale): (&CommandBarNativeSize, f32)) -> Self {
        Self {
            left_px: s.shell_left * scale,
            top_px: s.shell_top * scale,
            width_px: s.shell_width * scale,
            height_px: s.shell_height * scale,
        }
    }
}

pub(super) struct SyncCommandBarWindowed {
    pub(super) entity: Entity,
    pub(super) size_px: (f32, f32),
    pub(super) scale: f32,
    pub(super) measured: Option<(f32, f32)>,
    pub(super) owns_input: bool,
    pub(super) render_hidden: bool,
    pub(super) was_open: bool,
    pub(super) size_changed: bool,
}

impl Command for SyncCommandBarWindowed {
    type Out = ();

    fn apply(self, world: &mut World) {
        let bounds = world
            .query::<&WindowedPageFrames>()
            .iter(world)
            .next()
            .and_then(|frames| Option::<WindowedFrameRect>::from(&frames.0));
        let frame_res = CommandBarWindowedFrame::try_from((
            self.size_px.0,
            self.size_px.1,
            self.scale,
            self.measured.map(|(w, h)| Vec2::new(w, h)),
            bounds,
        ));
        let mut next_frame = None;
        let mut next_open = None;
        {
            let browsers = world.non_send::<Browsers>();
            match frame_res {
                Err(()) => set_windowed_hidden(browsers, &self.entity, true),
                Ok(frame) => {
                    let (fw, fh) = (frame.width_px, frame.height_px);
                    let (left, top) = if self.render_hidden {
                        (-fw - 16.0 * self.scale, -fh - 16.0 * self.scale)
                    } else {
                        (frame.left_px, frame.top_px)
                    };
                    if self.render_hidden && !self.owns_input {
                        set_windowed_focus(browsers, &self.entity, false);
                    }
                    set_windowed_frame(browsers, &self.entity, left, top, fw, fh, self.scale);
                    resize_browser(
                        browsers,
                        &self.entity,
                        Vec2::new(fw / self.scale, fh / self.scale),
                        self.scale,
                    );
                    if !self.render_hidden {
                        next_frame = Some(frame);
                        let r = CommandBarWindowedFrame::NATIVE_RADIUS_PX * self.scale;
                        set_windowed_corner_radius(browsers, &self.entity, r, self.scale, true);
                    }
                    set_windowed_hidden(browsers, &self.entity, false);
                    if self.render_hidden {
                        next_open = Some(false);
                    } else {
                        raise_windowed_to_front(browsers, &self.entity);
                        set_windowed_focus(browsers, &self.entity, true);
                        if !self.was_open || self.size_changed {
                            nudge_windowed_repaint(browsers, &self.entity);
                            next_open = Some(true);
                        }
                    }
                }
            }
        }
        if let Ok(mut route) = world.query::<&mut CommandBarRoute>().single_mut(world) {
            *route = CommandBarRoute::from((&*route, self.owns_input, next_frame, self.scale));
        }
        if let Some(open) = next_open
            && let Ok(mut entity) = world.get_entity_mut(self.entity)
        {
            if open && !self.was_open {
                entity.insert(CommandBarWindowedOpen);
            } else if !open && self.was_open {
                entity.remove::<CommandBarWindowedOpen>();
            }
        }
    }
}
