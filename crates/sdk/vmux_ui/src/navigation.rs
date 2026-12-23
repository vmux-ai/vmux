use crate::hooks::send;
use dioxus::prelude::{Key, ModifiersInteraction, MouseEvent};
use vmux_api::open_target::{OpenRequest, OpenTarget};

pub struct PageNavigation {
    url: String,
    target: OpenTarget,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct NavigationGesture {
    meta: bool,
    shift: bool,
}

impl NavigationGesture {
    pub fn from_mouse(event: &MouseEvent) -> Self {
        let modifiers = event.modifiers();
        Self {
            meta: modifiers.meta(),
            shift: modifiers.shift(),
        }
    }

    pub fn open_target(self) -> OpenTarget {
        if self.meta && self.shift {
            OpenTarget::InNewTab
        } else if self.meta {
            OpenTarget::InNewStack
        } else {
            OpenTarget::InPlace
        }
    }

    pub fn bookmark_target(self) -> Option<OpenTarget> {
        self.meta.then_some(OpenTarget::InNewTab)
    }
}

impl PageNavigation {
    pub fn click(url: impl Into<String>, event: &MouseEvent) {
        Self::gesture(url, NavigationGesture::from_mouse(event));
    }

    pub fn gesture(url: impl Into<String>, gesture: NavigationGesture) {
        Self {
            url: url.into(),
            target: gesture.open_target(),
        }
        .dispatch();
    }

    pub fn replace(url: impl Into<String>) {
        Self {
            url: url.into(),
            target: OpenTarget::InPlace,
        }
        .dispatch();
    }

    pub fn stack(url: impl Into<String>) {
        Self {
            url: url.into(),
            target: OpenTarget::InNewStack,
        }
        .dispatch();
    }

    pub fn tab(url: impl Into<String>) {
        Self {
            url: url.into(),
            target: OpenTarget::InNewTab,
        }
        .dispatch();
    }

    fn dispatch(self) {
        let _ = send(&OpenRequest {
            value: self.url,
            open: Some(self.target),
        });
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListNavIntent {
    Move(usize),
    Confirm,
    Cancel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ListKeyNav {
    pub len: usize,
    pub selected: usize,
    pub wrap: bool,
}

impl ListKeyNav {
    pub fn clamped(len: usize, selected: usize) -> Self {
        Self {
            len,
            selected,
            wrap: false,
        }
    }

    pub fn wrapping(len: usize, selected: usize) -> Self {
        Self {
            len,
            selected,
            wrap: true,
        }
    }

    pub fn intent_optional(
        len: usize,
        selected: Option<usize>,
        wrap: bool,
        key: &Key,
    ) -> Option<ListNavIntent> {
        if len == 0 {
            return matches!(key, Key::Escape).then_some(ListNavIntent::Cancel);
        }
        match (selected, key) {
            (None, Key::ArrowDown | Key::Home) => Some(ListNavIntent::Move(0)),
            (None, Key::ArrowUp | Key::End) => Some(ListNavIntent::Move(len - 1)),
            (None, Key::Escape) => Some(ListNavIntent::Cancel),
            (None, _) => None,
            (Some(current), _) => Self {
                len,
                selected: current,
                wrap,
            }
            .intent(key),
        }
    }

    pub fn intent(&self, key: &Key) -> Option<ListNavIntent> {
        if self.len == 0 {
            return matches!(key, Key::Escape).then_some(ListNavIntent::Cancel);
        }
        let current = self.selected.min(self.len - 1);
        match key {
            Key::ArrowDown => {
                let next = if current + 1 < self.len {
                    current + 1
                } else if self.wrap {
                    0
                } else {
                    self.len - 1
                };
                Some(ListNavIntent::Move(next))
            }
            Key::ArrowUp => {
                let next = if current > 0 {
                    current - 1
                } else if self.wrap {
                    self.len - 1
                } else {
                    0
                };
                Some(ListNavIntent::Move(next))
            }
            Key::Home => Some(ListNavIntent::Move(0)),
            Key::End => Some(ListNavIntent::Move(self.len - 1)),
            Key::Enter => Some(ListNavIntent::Confirm),
            Key::Escape => Some(ListNavIntent::Cancel),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_key_nav_handles_wrapping_clamping_confirm_and_cancel() {
        assert_eq!(
            ListKeyNav::wrapping(3, 2).intent(&Key::ArrowDown),
            Some(ListNavIntent::Move(0))
        );
        assert_eq!(
            ListKeyNav::wrapping(3, 0).intent(&Key::ArrowUp),
            Some(ListNavIntent::Move(2))
        );
        assert_eq!(
            ListKeyNav::clamped(3, 2).intent(&Key::ArrowDown),
            Some(ListNavIntent::Move(2))
        );
        assert_eq!(
            ListKeyNav::clamped(3, 0).intent(&Key::ArrowUp),
            Some(ListNavIntent::Move(0))
        );
        assert_eq!(
            ListKeyNav::clamped(3, 1).intent(&Key::Home),
            Some(ListNavIntent::Move(0))
        );
        assert_eq!(
            ListKeyNav::clamped(3, 1).intent(&Key::End),
            Some(ListNavIntent::Move(2))
        );
        assert_eq!(
            ListKeyNav::clamped(3, 1).intent(&Key::Enter),
            Some(ListNavIntent::Confirm)
        );
        assert_eq!(
            ListKeyNav::clamped(0, 0).intent(&Key::Escape),
            Some(ListNavIntent::Cancel)
        );
        assert_eq!(ListKeyNav::clamped(0, 0).intent(&Key::ArrowDown), None);
        assert_eq!(
            ListKeyNav::intent_optional(4, None, false, &Key::ArrowDown),
            Some(ListNavIntent::Move(0))
        );
        assert_eq!(
            ListKeyNav::intent_optional(4, None, false, &Key::ArrowUp),
            Some(ListNavIntent::Move(3))
        );
        assert_eq!(
            ListKeyNav::intent_optional(4, None, false, &Key::Escape),
            Some(ListNavIntent::Cancel)
        );
    }
}
