use bevy_ecs::prelude::{Component, Message};
use vmux_flex::prelude::*;

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowOverlay;

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct FixedWindowOverlay;

#[derive(Message, Clone, Copy, Debug, Default)]
pub struct PopupDismissRequest;

#[derive(Component, Clone, Copy, Debug)]
#[component(storage = "SparseSet")]
pub struct OverlayShownInline;

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct ActiveAnnotationSpace(pub String);

#[derive(Component, Default, Clone, Copy, Debug, PartialEq)]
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

impl From<(Display, Visibility, bool, bool)> for OverlayState {
    fn from(
        (display, visibility, has_keyboard_target, shown_inline): (Display, Visibility, bool, bool),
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
}

impl<'a> FromIterator<(&'a Node, &'a Visibility, bool, bool)> for OverlayState {
    fn from_iter<T: IntoIterator<Item = (&'a Node, &'a Visibility, bool, bool)>>(iter: T) -> Self {
        let mut state = Self::Closed;
        for (node, visibility, has_keyboard_target, shown_inline) in iter {
            state = state.max(Self::from((
                node.display,
                *visibility,
                has_keyboard_target,
                shown_inline,
            )));
        }
        state
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_keyboard_target_is_closed() {
        assert_eq!(
            OverlayState::from((Display::Flex, Visibility::Visible, false, false)),
            OverlayState::Closed
        );
    }

    #[test]
    fn display_none_is_closed_even_with_keyboard_target() {
        assert_eq!(
            OverlayState::from((Display::None, Visibility::Visible, true, false)),
            OverlayState::Closed
        );
    }

    #[test]
    fn hidden_surface_with_keyboard_target_still_owns_input() {
        let state = OverlayState::from((Display::Flex, Visibility::Hidden, true, false));

        assert_eq!(state, OverlayState::Revealing);
        assert!(state != OverlayState::Closed);
        assert!(state != OverlayState::Shown);
    }

    #[test]
    fn visible_surface_with_keyboard_target_is_shown() {
        let state = OverlayState::from((Display::Flex, Visibility::Visible, true, false));

        assert_eq!(state, OverlayState::Shown);
        assert!(state != OverlayState::Closed);
        assert!(state == OverlayState::Shown);
    }

    #[test]
    fn closed_owns_nothing() {
        assert!(!(OverlayState::Closed != OverlayState::Closed));
        assert!(OverlayState::Closed != OverlayState::Shown);
    }

    #[test]
    fn an_inline_surface_is_shown_however_the_overlay_node_looks() {
        assert_eq!(
            OverlayState::from((Display::None, Visibility::Hidden, false, true)),
            OverlayState::Shown
        );
    }

    #[test]
    fn the_furthest_along_overlay_is_the_greatest() {
        assert!(OverlayState::Revealing > OverlayState::Closed);
        assert!(OverlayState::Shown > OverlayState::Revealing);
    }
}
