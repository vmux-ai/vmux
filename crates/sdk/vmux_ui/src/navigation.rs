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

impl From<PageNavigation> for OpenRequest {
    fn from(nav: PageNavigation) -> Self {
        Self {
            value: nav.url,
            open: Some(nav.target),
        }
    }
}

impl PageNavigation {
    pub fn click(url: impl Into<String>, event: &MouseEvent) {
        Self::gesture(url, NavigationGesture::from_mouse(event));
    }

    pub fn gesture(url: impl Into<String>, gesture: NavigationGesture) {
        let _ = send(&OpenRequest::from(Self {
            url: url.into(),
            target: gesture.open_target(),
        }));
    }

    pub fn replace(url: impl Into<String>) {
        let _ = send(&OpenRequest::from(Self {
            url: url.into(),
            target: OpenTarget::InPlace,
        }));
    }

    pub fn stack(url: impl Into<String>) {
        let _ = send(&OpenRequest::from(Self {
            url: url.into(),
            target: OpenTarget::InNewStack,
        }));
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

impl TryFrom<(ListKeyNav, &Key)> for ListNavIntent {
    type Error = ();

    fn try_from((nav, key): (ListKeyNav, &Key)) -> Result<Self, Self::Error> {
        if nav.len == 0 {
            return matches!(key, Key::Escape).then_some(Self::Cancel).ok_or(());
        }
        let current = nav.selected.min(nav.len - 1);
        match key {
            Key::ArrowDown => {
                let next = if current + 1 < nav.len {
                    current + 1
                } else if nav.wrap {
                    0
                } else {
                    nav.len - 1
                };
                Ok(Self::Move(next))
            }
            Key::ArrowUp => {
                let next = if current > 0 {
                    current - 1
                } else if nav.wrap {
                    nav.len - 1
                } else {
                    0
                };
                Ok(Self::Move(next))
            }
            Key::Home => Ok(Self::Move(0)),
            Key::End => Ok(Self::Move(nav.len - 1)),
            Key::Enter => Ok(Self::Confirm),
            Key::Escape => Ok(Self::Cancel),
            _ => Err(()),
        }
    }
}

impl ListKeyNav {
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
            (Some(current), _) => ListNavIntent::try_from((
                Self {
                    len,
                    selected: current,
                    wrap,
                },
                key,
            ))
            .ok(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_key_nav_handles_wrapping_clamping_confirm_and_cancel() {
        let wrapping = |len, selected| ListKeyNav {
            len,
            selected,
            wrap: true,
        };
        assert_eq!(
            ListNavIntent::try_from((wrapping(3, 2), &Key::ArrowDown)).ok(),
            Some(ListNavIntent::Move(0))
        );
        assert_eq!(
            ListNavIntent::try_from((wrapping(3, 0), &Key::ArrowUp)).ok(),
            Some(ListNavIntent::Move(2))
        );
        let clamped = |len, selected| ListKeyNav {
            len,
            selected,
            wrap: false,
        };
        assert_eq!(
            ListNavIntent::try_from((clamped(3, 2), &Key::ArrowDown)).ok(),
            Some(ListNavIntent::Move(2))
        );
        assert_eq!(
            ListNavIntent::try_from((clamped(3, 0), &Key::ArrowUp)).ok(),
            Some(ListNavIntent::Move(0))
        );
        assert_eq!(
            ListNavIntent::try_from((clamped(3, 1), &Key::Home)).ok(),
            Some(ListNavIntent::Move(0))
        );
        assert_eq!(
            ListNavIntent::try_from((clamped(3, 1), &Key::End)).ok(),
            Some(ListNavIntent::Move(2))
        );
        assert_eq!(
            ListNavIntent::try_from((clamped(3, 1), &Key::Enter)).ok(),
            Some(ListNavIntent::Confirm)
        );
        assert_eq!(
            ListNavIntent::try_from((clamped(0, 0), &Key::Escape)).ok(),
            Some(ListNavIntent::Cancel)
        );
        assert_eq!(
            ListNavIntent::try_from((clamped(0, 0), &Key::ArrowDown)).ok(),
            None
        );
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
