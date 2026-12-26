use bevy::prelude::*;
use vmux_cef::prelude::{Browsers, set_windowed_interactive};
use vmux_flex::prelude::{ComputedNode, Visibility};
use vmux_layout::active_pane::ActiveStack;
use vmux_layout::settings::LayoutSettings;
pub(crate) use vmux_webview::WindowedFrameRect;

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct RaisedWindowedFrame(pub(super) (i32, i32, i32, i32, u32));

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct WindowedInteractivity {
    pub(super) generation: u64,
    pub(super) interactive: bool,
}

#[derive(Component, Clone, Copy, Debug, Default)]
pub(super) struct WindowedFrameVisible;

#[derive(Component, Clone, Copy, Debug, Default)]
pub(super) struct WindowedFrameTracked;

#[derive(Component, Clone, Copy, Debug, Default)]
pub(super) struct CommandBarWindowedOpen;

#[derive(Component, Clone, Copy, PartialEq, Debug, Default)]
pub(crate) struct FocusRing {
    pub(crate) width: f32,
    pub(crate) rgb: [f32; 3],
}

impl
    From<(
        Entity,
        &ActiveStack,
        usize,
        Option<(&str, ActiveStack)>,
        Option<&str>,
        &LayoutSettings,
        f32,
    )> for FocusRing
{
    fn from(
        (stack, focus, visible_pane_count, agent, page_url, settings, scale): (
            Entity,
            &ActiveStack,
            usize,
            Option<(&str, ActiveStack)>,
            Option<&str>,
            &LayoutSettings,
            f32,
        ),
    ) -> Self {
        let width = settings.focus_ring.width * scale;
        let user = &settings.focus_ring.color;
        if focus.stack == Some(stack) && visible_pane_count > 1 {
            return Self {
                width,
                rgb: [user.r, user.g, user.b],
            };
        }
        if let Some((profile, _)) = agent {
            let own_session = page_url
                .and_then(vmux_api::VmuxRoute::parse)
                .is_some_and(|route| {
                    route.host() == "sessions"
                        && route
                            .path()
                            .trim_matches('/')
                            .split('/')
                            .next()
                            .is_some_and(|sid| !sid.is_empty() && sid == profile)
                });
            if !own_session {
                return Self {
                    width,
                    rgb: vmux_api::avatar::IdenticonSpec::accent_rgb(profile),
                };
            }
        }
        Self {
            width: 0.0,
            rgb: [user.r, user.g, user.b],
        }
    }
}

#[derive(Component, Clone, Copy, PartialEq, Debug)]
pub(crate) struct PaneFrame {
    pub(crate) left: f32,
    pub(crate) top: f32,
    pub(crate) width: f32,
    pub(crate) height: f32,
}

#[derive(Component, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) struct AllCorners(pub(crate) bool);

impl PaneFrame {
    pub(super) fn from_windowed(frame: WindowedFrameRect, scale: f32) -> Option<Self> {
        if !scale.is_finite() || scale <= 0.0 {
            return None;
        }

        Some(Self {
            left: frame.left / scale,
            top: frame.top / scale,
            width: frame.width / scale,
            height: frame.height / scale,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum HiddenWebviewSizing {
    Render,
    HideKeepSize,
    Collapse,
}

impl HiddenWebviewSizing {
    pub(super) fn windowed_frame(rect: &ComputedNode) -> Option<WindowedFrameRect> {
        let node = vmux_flex::NodeRect::from(rect);
        if node.is_empty() {
            return None;
        }
        let min = node.min();
        Some(WindowedFrameRect {
            left: min.x,
            top: min.y,
            width: rect.size.x,
            height: rect.size.y,
        })
    }

    pub(super) fn z_position(
        layout_captures_pointer: bool,
        presentation: vmux_layout::presentation::Layer,
    ) -> f64 {
        if layout_captures_pointer {
            return 0.0;
        }
        match presentation {
            vmux_layout::presentation::Layer::Retained => 600.0,
            vmux_layout::presentation::Layer::Incoming => 400.0,
            vmux_layout::presentation::Layer::Current => 500.0,
            vmux_layout::presentation::Layer::Hidden => 0.0,
        }
    }

    pub(super) fn should_hide_windowed(
        was_visible: bool,
        was_raised: bool,
        newly_windowed: bool,
    ) -> bool {
        was_visible || !was_raised || newly_windowed
    }

    pub(super) fn classify(renderable: bool, under_inactive_tab: bool) -> Self {
        if renderable {
            Self::Render
        } else if under_inactive_tab {
            Self::HideKeepSize
        } else {
            Self::Collapse
        }
    }

    pub(super) fn is_renderable(
        size_px: Vec2,
        visibility: Option<&Visibility>,
        pending_reveal: bool,
    ) -> bool {
        (pending_reveal || !matches!(visibility, Some(Visibility::Hidden)))
            && size_px.x > 0.0
            && size_px.y > 0.0
    }
}

pub(super) struct SyncWindowedInteractivity {
    pub(super) entity: Entity,
    pub(super) current: Option<WindowedInteractivity>,
    pub(super) generation: u64,
    pub(super) interactive: bool,
}

impl Command for SyncWindowedInteractivity {
    type Out = ();

    fn apply(self, world: &mut World) {
        let next = WindowedInteractivity {
            generation: self.generation,
            interactive: self.interactive,
        };
        if self.current == Some(next) {
            return;
        }
        if let Some(browsers) = world.get_non_send::<Browsers>() {
            set_windowed_interactive(browsers, &self.entity, self.interactive);
        }
        if let Ok(mut entity) = world.get_entity_mut(self.entity) {
            entity.insert(next);
        }
    }
}

pub(super) struct RecordWindowedVisibility {
    pub(super) entity: Entity,
    pub(super) shown: bool,
    pub(super) was_visible: bool,
    pub(super) was_raised: bool,
    pub(super) was_tracked: bool,
    pub(super) clear_frame: bool,
}

impl Command for RecordWindowedVisibility {
    type Out = ();

    fn apply(self, world: &mut World) {
        if self.clear_frame
            && let Ok(mut entity) = world.get_entity_mut(self.entity)
        {
            entity.remove::<(PaneFrame, FocusRing, AllCorners)>();
        }
        if self.shown {
            let Ok(mut entity) = world.get_entity_mut(self.entity) else {
                return;
            };
            if !self.was_visible {
                entity.insert(WindowedFrameVisible);
            }
            if !self.was_tracked {
                entity.insert(WindowedFrameTracked);
            }
            return;
        }
        if HiddenWebviewSizing::should_hide_windowed(
            self.was_visible,
            self.was_raised,
            !self.was_tracked,
        ) && let Some(browsers) = world.get_non_send::<Browsers>()
        {
            browsers.set_windowed_hidden(&self.entity, true);
        }
        let Ok(mut entity) = world.get_entity_mut(self.entity) else {
            return;
        };
        if self.was_visible {
            entity.remove::<WindowedFrameVisible>();
        }
        if !self.was_tracked {
            entity.insert(WindowedFrameTracked);
        }
    }
}
