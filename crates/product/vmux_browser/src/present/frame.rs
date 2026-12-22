use bevy::prelude::*;
use vmux_flex::prelude::{ComputedNode, Visibility};
use vmux_layout::active_pane::ActiveStack;
use vmux_layout::settings::LayoutSettings;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct WindowedFrameRect {
    pub(crate) left: f32,
    pub(crate) top: f32,
    pub(crate) width: f32,
    pub(crate) height: f32,
}

impl WindowedFrameRect {
    pub(super) fn from_node(rect: &ComputedNode) -> Option<Self> {
        if vmux_flex::NodeGeometry::is_empty(rect) {
            return None;
        }
        let min = vmux_flex::NodeGeometry::min(rect);
        Some(Self {
            left: min.x,
            top: min.y,
            width: rect.size.x,
            height: rect.size.y,
        })
    }

    pub(super) fn for_page(pane: Self, header: Option<Self>, visible_pane_count: usize) -> Self {
        let Some(header) = header else {
            return pane;
        };
        let (left, right) = if visible_pane_count == 1 {
            (header.left.ceil(), header.right().floor())
        } else {
            (pane.left.ceil(), pane.right().floor())
        };
        let top = header.bottom().ceil().max(pane.top.ceil());
        let bottom = pane.bottom().floor();
        if right <= left || bottom <= top {
            return pane;
        }
        Self {
            left,
            top,
            width: right - left,
            height: bottom - top,
        }
    }

    pub(super) fn all_corners(layout_hidden: bool, visible_pane_count: usize) -> bool {
        layout_hidden || visible_pane_count > 1
    }

    pub(crate) fn right(self) -> f32 {
        self.left + self.width
    }

    pub(crate) fn bottom(self) -> f32 {
        self.top + self.height
    }

    pub(crate) fn contains(self, point: Vec2) -> bool {
        point.x >= self.left
            && point.x <= self.right()
            && point.y >= self.top
            && point.y <= self.bottom()
    }

    pub(super) fn needs_reveal(
        became_visible: bool,
        browser_ready: bool,
        was_raised: bool,
    ) -> bool {
        became_visible || (browser_ready && !was_raised)
    }

    pub(super) fn is_visible(
        renderable: bool,
        tab_active: bool,
        stack_active: bool,
        stack_previous: bool,
    ) -> bool {
        renderable && tab_active && (stack_active || stack_previous)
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
}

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

#[derive(bevy::ecs::system::SystemParam)]
pub(super) struct FocusRingResolver<'w, 's> {
    focus: vmux_layout::stack::FocusedStack<'w, 's>,
    active_panes: vmux_layout::active_pane::ActivePaneQuery<'w, 's>,
    settings: Res<'w, LayoutSettings>,
}

impl FocusRingResolver<'_, '_> {
    pub(super) fn windowed_for(
        &self,
        stack: Entity,
        pane_entity: Entity,
        visible_pane_count: usize,
        page_url: Option<&str>,
        scale: f32,
    ) -> (f32, [f32; 3]) {
        Self::resolve(
            stack,
            &self.focus,
            visible_pane_count,
            self.active_panes.agent_in_pane(pane_entity),
            page_url,
            &self.settings,
            scale,
        )
    }

    pub(super) fn resolve(
        stack: Entity,
        focus: &ActiveStack,
        visible_pane_count: usize,
        agent: Option<(&str, ActiveStack)>,
        page_url: Option<&str>,
        settings: &LayoutSettings,
        scale: f32,
    ) -> (f32, [f32; 3]) {
        let width = settings.focus_ring.width * scale;
        let user = &settings.focus_ring.color;
        if focus.stack == Some(stack) && visible_pane_count > 1 {
            return (width, [user.r, user.g, user.b]);
        }
        if let Some((profile, _)) = agent
            && !Self::is_own_session(profile, page_url)
        {
            return (width, vmux_api::avatar::IdenticonSpec::accent_rgb(profile));
        }
        (0.0, [user.r, user.g, user.b])
    }

    fn is_own_session(profile: &str, page_url: Option<&str>) -> bool {
        let Some(url) = page_url else {
            return false;
        };
        let Some(route) = vmux_api::VmuxRoute::parse(url) else {
            return false;
        };
        route.host() == "sessions"
            && route
                .path()
                .trim_matches('/')
                .split('/')
                .next()
                .is_some_and(|sid| !sid.is_empty() && sid == profile)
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
