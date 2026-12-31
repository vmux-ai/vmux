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

impl From<&MouseEvent> for NavigationGesture {
    fn from(event: &MouseEvent) -> Self {
        let modifiers = event.modifiers();
        Self {
            meta: modifiers.meta(),
            shift: modifiers.shift(),
        }
    }
}

impl From<NavigationGesture> for OpenTarget {
    fn from(gesture: NavigationGesture) -> Self {
        if gesture.meta && gesture.shift {
            Self::InNewTab
        } else if gesture.meta {
            Self::InNewStack
        } else {
            Self::InPlace
        }
    }
}

impl From<NavigationGesture> for Option<OpenTarget> {
    fn from(gesture: NavigationGesture) -> Self {
        gesture.meta.then_some(OpenTarget::InNewTab)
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

impl From<(&str, &MouseEvent)> for PageNavigation {
    fn from((url, event): (&str, &MouseEvent)) -> Self {
        Self {
            url: url.to_string(),
            target: OpenTarget::from(NavigationGesture::from(event)),
        }
    }
}

impl From<(String, &MouseEvent)> for PageNavigation {
    fn from((url, event): (String, &MouseEvent)) -> Self {
        Self {
            url,
            target: OpenTarget::from(NavigationGesture::from(event)),
        }
    }
}

impl From<&str> for PageNavigation {
    fn from(url: &str) -> Self {
        Self {
            url: url.to_string(),
            target: OpenTarget::InPlace,
        }
    }
}

impl From<String> for PageNavigation {
    fn from(url: String) -> Self {
        Self {
            url,
            target: OpenTarget::InPlace,
        }
    }
}

impl From<PageNavigation> for () {
    fn from(navigation: PageNavigation) -> Self {
        let _ = send(&OpenRequest::from(navigation));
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

impl TryFrom<(usize, Option<usize>, bool, &Key)> for ListNavIntent {
    type Error = ();

    fn try_from(
        (len, selected, wrap, key): (usize, Option<usize>, bool, &Key),
    ) -> Result<Self, ()> {
        if len == 0 {
            return matches!(key, Key::Escape).then_some(Self::Cancel).ok_or(());
        }
        match (selected, key) {
            (None, Key::ArrowDown | Key::Home) => Ok(Self::Move(0)),
            (None, Key::ArrowUp | Key::End) => Ok(Self::Move(len - 1)),
            (None, Key::Escape) => Ok(Self::Cancel),
            (None, _) => Err(()),
            (Some(current), _) => Self::try_from((
                ListKeyNav {
                    len,
                    selected: current,
                    wrap,
                },
                key,
            )),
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
            ListNavIntent::try_from((4, None, false, &Key::ArrowDown)).ok(),
            Some(ListNavIntent::Move(0))
        );
        assert_eq!(
            ListNavIntent::try_from((4, None, false, &Key::ArrowUp)).ok(),
            Some(ListNavIntent::Move(3))
        );
        assert_eq!(
            ListNavIntent::try_from((4, None, false, &Key::Escape)).ok(),
            Some(ListNavIntent::Cancel)
        );
    }
}
