#[cfg(feature = "tui")]
use crate::primitives::View;
#[cfg(feature = "tui")]
use crate::surface::{Axis, Renderer, SurfaceKeyCode, SurfaceKeyEvent, use_renderer};
use dioxus::prelude::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum RovingOrientation {
    #[default]
    Horizontal,
    Vertical,
    Both,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RovingKey {
    Prev,
    Next,
    First,
    Last,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RovingIndexQuery {
    pub orientation: RovingOrientation,
    pub key: RovingKey,
    pub count: usize,
    pub active: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RovingIndexResult(pub Option<usize>);

impl From<RovingIndexQuery> for RovingIndexResult {
    fn from(query: RovingIndexQuery) -> Self {
        let _ = query.orientation;
        if query.count == 0 {
            return Self(None);
        }
        let last = query.count - 1;
        let current = query.active.min(last);
        let next = match query.key {
            RovingKey::First => 0,
            RovingKey::Last => last,
            RovingKey::Next => {
                if current >= last {
                    0
                } else {
                    current + 1
                }
            }
            RovingKey::Prev => {
                if current == 0 {
                    last
                } else {
                    current - 1
                }
            }
        };
        Self(Some(next))
    }
}

#[component]
pub fn RovingTabindex(
    #[props(default)] orientation: RovingOrientation,
    item_count: usize,
    active_index: usize,
    on_select: EventHandler<usize>,
    #[props(default)] role: Option<String>,
    #[props(default)] label: Option<String>,
    children: Element,
) -> Element {
    #[cfg(feature = "tui")]
    if use_renderer() == Renderer::Tui {
        let axis = match orientation {
            RovingOrientation::Horizontal => Axis::Horizontal,
            RovingOrientation::Vertical | RovingOrientation::Both => Axis::Vertical,
        };
        return rsx! {
            View {
                axis,
                focusable: true,
                on_key: move |event: SurfaceKeyEvent| {
                    let roving_key = match (orientation, event.code) {
                        (_, SurfaceKeyCode::Home) => Some(RovingKey::First),
                        (_, SurfaceKeyCode::End) => Some(RovingKey::Last),
                        (
                            RovingOrientation::Horizontal | RovingOrientation::Both,
                            SurfaceKeyCode::Left,
                        ) => Some(RovingKey::Prev),
                        (
                            RovingOrientation::Horizontal | RovingOrientation::Both,
                            SurfaceKeyCode::Right,
                        ) => Some(RovingKey::Next),
                        (
                            RovingOrientation::Vertical | RovingOrientation::Both,
                            SurfaceKeyCode::Up,
                        ) => Some(RovingKey::Prev),
                        (
                            RovingOrientation::Vertical | RovingOrientation::Both,
                            SurfaceKeyCode::Down,
                        ) => Some(RovingKey::Next),
                        _ => None,
                    };
                    let Some(key) = roving_key else {
                        return;
                    };
                    let result = RovingIndexResult::from(RovingIndexQuery {
                        orientation,
                        key,
                        count: item_count,
                        active: active_index,
                    });
                    if let Some(next_index) = result.0 {
                        on_select.call(next_index);
                    }
                },
                {children}
            }
        };
    }

    let aria_orientation = match orientation {
        RovingOrientation::Horizontal => Some("horizontal"),
        RovingOrientation::Vertical => Some("vertical"),
        RovingOrientation::Both => None,
    };
    let data_orientation = match orientation {
        RovingOrientation::Horizontal => "horizontal",
        RovingOrientation::Vertical => "vertical",
        RovingOrientation::Both => "both",
    };

    rsx! {
        div {
            role: role.as_deref(),
            aria_label: label.as_deref(),
            aria_orientation,
            "data-roving-tabindex": "",
            "data-roving-orientation": data_orientation,
            "data-roving-active": "{active_index}",
            class: "focus:outline-none",
            onkeydown: move |event: KeyboardEvent| {
                let roving_key = match (orientation, event.key()) {
                    (_, Key::Home) => Some(RovingKey::First),
                    (_, Key::End) => Some(RovingKey::Last),
                    (RovingOrientation::Horizontal | RovingOrientation::Both, Key::ArrowLeft) => {
                        Some(RovingKey::Prev)
                    }
                    (RovingOrientation::Horizontal | RovingOrientation::Both, Key::ArrowRight) => {
                        Some(RovingKey::Next)
                    }
                    (RovingOrientation::Vertical | RovingOrientation::Both, Key::ArrowUp) => {
                        Some(RovingKey::Prev)
                    }
                    (RovingOrientation::Vertical | RovingOrientation::Both, Key::ArrowDown) => {
                        Some(RovingKey::Next)
                    }
                    _ => None,
                };
                let Some(key) = roving_key else {
                    return;
                };
                let result = RovingIndexResult::from(RovingIndexQuery {
                    orientation,
                    key,
                    count: item_count,
                    active: active_index,
                });
                if let Some(next_index) = result.0 {
                    event.prevent_default();
                    on_select.call(next_index);
                }
            },
            {children}
        }
    }
}
