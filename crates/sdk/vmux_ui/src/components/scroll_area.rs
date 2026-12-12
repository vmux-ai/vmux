use crate::cn::cn;
use dioxus::prelude::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScrollOrientation {
    #[default]
    Vertical,
    Horizontal,
    Both,
}

impl ScrollOrientation {
    fn overflow_class(self) -> &'static str {
        match self {
            Self::Vertical => "overflow-y-auto overflow-x-hidden",
            Self::Horizontal => "overflow-x-auto overflow-y-hidden",
            Self::Both => "overflow-auto",
        }
    }
}

#[component]
pub fn ScrollArea(
    #[props(default)] orientation: ScrollOrientation,
    #[props(default)] class: String,
    children: Element,
) -> Element {
    rsx! {
        div {
            "data-slot": "scroll-area",
            class: cn(["vmux-scroll-area min-h-0 min-w-0", orientation.overflow_class(), class.as_str()]),
            {children}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::core::VirtualDom;

    #[component]
    fn ScrollAreaDemo() -> Element {
        rsx! { ScrollArea { class: "h-32".to_string(), "Scrollable content" } }
    }

    #[test]
    fn scroll_area_applies_custom_scrollbar_class() {
        let mut dom = VirtualDom::new(ScrollAreaDemo);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("vmux-scroll-area"), "{html}");
        assert!(html.contains("Scrollable content"), "{html}");
    }
}
