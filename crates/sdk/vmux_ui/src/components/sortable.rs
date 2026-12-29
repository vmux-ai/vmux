use crate::cn::cn;
use dioxus::prelude::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DropPlacement {
    #[default]
    Before,
    Inside,
    After,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DropHit {
    pub pointer_offset: f64,
    pub item_size: f64,
    pub allow_inside: bool,
}

impl From<DropHit> for DropPlacement {
    fn from(hit: DropHit) -> Self {
        if !hit.item_size.is_finite() || hit.item_size <= 0.0 {
            return Self::After;
        }
        let offset = if hit.pointer_offset.is_finite() {
            hit.pointer_offset
        } else {
            0.0
        };
        let ratio = (offset / hit.item_size).clamp(0.0, 1.0);
        if hit.allow_inside {
            if ratio < 0.25 {
                Self::Before
            } else if ratio > 0.75 {
                Self::After
            } else {
                Self::Inside
            }
        } else if ratio < 0.5 {
            Self::Before
        } else {
            Self::After
        }
    }
}

#[component]
pub fn DropIndicator(
    placement: DropPlacement,
    #[props(default)] active: bool,
    #[props(default)] class: String,
    children: Element,
) -> Element {
    let highlight = if !active {
        ""
    } else {
        match placement {
            DropPlacement::Before => "border-t-2 border-t-primary",
            DropPlacement::Inside => "bg-primary-subtle ring-1 ring-primary-border",
            DropPlacement::After => "border-b-2 border-b-primary",
        }
    };
    rsx! {
        div {
            "data-vmux-drop-indicator": if active { "active" } else { "idle" },
            class: cn(["relative transition-colors", highlight, class.as_str()]),
            {children}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drop_hit_computes_before_inside_and_after_zones() {
        assert_eq!(
            DropPlacement::from(DropHit {
                pointer_offset: 5.0,
                item_size: 40.0,
                allow_inside: false,
            }),
            DropPlacement::Before
        );
        assert_eq!(
            DropPlacement::from(DropHit {
                pointer_offset: 25.0,
                item_size: 40.0,
                allow_inside: false,
            }),
            DropPlacement::After
        );
        assert_eq!(
            DropPlacement::from(DropHit {
                pointer_offset: 20.0,
                item_size: 40.0,
                allow_inside: true,
            }),
            DropPlacement::Inside
        );
    }
}
