use crate::native_bridge::NativeBridge;
use bevy::prelude::*;
use bevy_cef::prelude::{BinIpcSurfaceGeneration, Browsers};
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
        if vmux_flex::ComputedNodeOps(rect).is_empty() {
            return None;
        }
        let min = vmux_flex::ComputedNodeOps(rect).min();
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

#[derive(Resource, Default)]
pub(super) struct FrameSyncMemory {
    pub(super) raised_frame: std::collections::HashMap<Entity, (i32, i32, i32, i32, u32)>,
    interactivity: std::collections::HashMap<Entity, (u64, bool)>,
    pub(super) visible_pages: Vec<Entity>,
    pub(super) visible_frames: Vec<WindowedFrameRect>,
    last_windowed_pages: Vec<Entity>,
    pub(super) command_bar_open: bool,
}

pub(super) struct FrameSyncMemoryMut<'a>(pub(super) &'a mut FrameSyncMemory);

impl FrameSyncMemoryMut<'_> {
    pub(super) fn finalize_windowed_pass(
        &mut self,
        browsers: &Browsers,
        visible: Vec<Entity>,
        hidden: Vec<Entity>,
    ) -> Vec<Entity> {
        let current_windowed: Vec<Entity> = visible.iter().chain(&hidden).copied().collect();
        self.0
            .raised_frame
            .retain(|entity, _| current_windowed.contains(entity));
        self.0
            .interactivity
            .retain(|entity, _| current_windowed.contains(entity));
        let removed: Vec<Entity> = self
            .0
            .last_windowed_pages
            .iter()
            .copied()
            .filter(|entity| !current_windowed.contains(entity))
            .collect();
        let newly_windowed: Vec<Entity> = current_windowed
            .iter()
            .copied()
            .filter(|entity| !self.0.last_windowed_pages.contains(entity))
            .collect();
        let ever_shown: Vec<Entity> = self.0.raised_frame.keys().copied().collect();
        for entity in FrameSyncMemoryOps::pages_to_hide(
            &hidden,
            &self.0.visible_pages,
            &ever_shown,
            &newly_windowed,
        ) {
            browsers.set_windowed_hidden(&entity, true);
        }
        self.0.visible_pages = visible;
        self.0.last_windowed_pages = current_windowed;
        self.0.visible_frames =
            NativeBridge::set_windowed_page_frames(std::mem::take(&mut self.0.visible_frames));
        removed
    }

    pub(super) fn sync_interactivity(
        &mut self,
        browsers: &Browsers,
        entity: Entity,
        generation: Option<&BinIpcSurfaceGeneration>,
        interactive: bool,
    ) {
        let generation = generation.map_or(0, |generation| generation.0);
        let next = (generation, interactive);
        if self.0.interactivity.get(&entity) == Some(&next) {
            return;
        }
        browsers.set_windowed_interactive(&entity, interactive);
        self.0.interactivity.insert(entity, next);
    }
}

pub(super) struct FrameSyncMemoryOps<'a>(#[allow(dead_code)] pub(super) &'a FrameSyncMemory);

impl FrameSyncMemoryOps<'_> {
    pub(super) fn pages_to_hide(
        hidden: &[Entity],
        prev_visible: &[Entity],
        ever_shown: &[Entity],
        newly_windowed: &[Entity],
    ) -> Vec<Entity> {
        hidden
            .iter()
            .copied()
            .filter(|entity| {
                prev_visible.contains(entity)
                    || !ever_shown.contains(entity)
                    || newly_windowed.contains(entity)
            })
            .collect()
    }

    pub(super) fn hidden_webview_sizing(
        renderable: bool,
        under_inactive_tab: bool,
    ) -> HiddenWebviewSizing {
        if renderable {
            HiddenWebviewSizing::Render
        } else if under_inactive_tab {
            HiddenWebviewSizing::HideKeepSize
        } else {
            HiddenWebviewSizing::Collapse
        }
    }
}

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
