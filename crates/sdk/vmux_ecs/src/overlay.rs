use bevy_ecs::prelude::{Component, Has, Message, Query, Resource, With};
use bevy_ecs::system::SystemParam;
use vmux_flex::prelude::*;

use crate::KeyboardOwner;

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowOverlay;

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct FixedWindowOverlay;

#[derive(Message, Clone, Copy, Debug, Default)]
pub struct PopupDismissRequest;

#[derive(Component, Clone, Copy, Debug)]
#[component(storage = "SparseSet")]
pub struct OverlayShownInline;

#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct ActiveAnnotationSpace(pub String);

#[derive(Resource, Default, Clone, Copy, Debug, PartialEq)]
pub struct AnnotationViewportInset {
    pub left_px: f32,
    pub top_px: f32,
    pub right_px: f32,
    pub bottom_px: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum OverlayState {
    #[default]
    Closed,
    Revealing,
    Shown,
}

impl OverlayState {
    pub fn resolve(
        display: Display,
        visibility: Visibility,
        has_keyboard_target: bool,
        shown_inline: bool,
    ) -> Self {
        if shown_inline {
            return Self::Shown;
        }
        if display == Display::None || !has_keyboard_target {
            Self::Closed
        } else if visibility == Visibility::Hidden {
            Self::Revealing
        } else {
            Self::Shown
        }
    }

    pub fn from_surfaces<'a>(
        surfaces: impl Iterator<Item = (&'a Node, &'a Visibility, bool, bool)>,
    ) -> Self {
        let mut state = Self::Closed;
        for (node, visibility, has_keyboard_target, shown_inline) in surfaces {
            state = state.max(Self::resolve(
                node.display,
                *visibility,
                has_keyboard_target,
                shown_inline,
            ));
        }
        state
    }

    pub fn owns_input(self) -> bool {
        !matches!(self, Self::Closed)
    }

    pub fn is_shown(self) -> bool {
        matches!(self, Self::Shown)
    }

    pub fn is_revealing(self) -> bool {
        matches!(self, Self::Revealing)
    }
}

type OverlayStateQuery<'w, 's> = Query<
    'w,
    's,
    (
        &'static Node,
        &'static Visibility,
        Has<KeyboardOwner>,
        Has<OverlayShownInline>,
    ),
    With<WindowOverlay>,
>;

#[derive(SystemParam)]
pub struct Overlay<'w, 's> {
    surfaces: OverlayStateQuery<'w, 's>,
}

impl Overlay<'_, '_> {
    pub fn state(&self) -> OverlayState {
        OverlayState::from_surfaces(self.surfaces.iter())
    }

    pub fn owns_input(&self) -> bool {
        self.state().owns_input()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_keyboard_target_is_closed() {
        assert_eq!(
            OverlayState::resolve(Display::Flex, Visibility::Visible, false, false),
            OverlayState::Closed
        );
    }

    #[test]
    fn display_none_is_closed_even_with_keyboard_target() {
        assert_eq!(
            OverlayState::resolve(Display::None, Visibility::Visible, true, false),
            OverlayState::Closed
        );
    }

    #[test]
    fn hidden_surface_with_keyboard_target_still_owns_input() {
        let state = OverlayState::resolve(Display::Flex, Visibility::Hidden, true, false);

        assert_eq!(state, OverlayState::Revealing);
        assert!(state.owns_input());
        assert!(!state.is_shown());
    }

    #[test]
    fn visible_surface_with_keyboard_target_is_shown() {
        let state = OverlayState::resolve(Display::Flex, Visibility::Visible, true, false);

        assert_eq!(state, OverlayState::Shown);
        assert!(state.owns_input());
        assert!(state.is_shown());
    }

    #[test]
    fn closed_owns_nothing() {
        assert!(!OverlayState::Closed.owns_input());
        assert!(!OverlayState::Closed.is_shown());
        assert!(!OverlayState::Closed.is_revealing());
    }

    #[test]
    fn an_inline_surface_is_shown_however_the_overlay_node_looks() {
        assert_eq!(
            OverlayState::resolve(Display::None, Visibility::Hidden, false, true),
            OverlayState::Shown
        );
    }

    #[test]
    fn the_furthest_along_overlay_is_the_greatest() {
        assert!(OverlayState::Revealing > OverlayState::Closed);
        assert!(OverlayState::Shown > OverlayState::Revealing);
    }
}
