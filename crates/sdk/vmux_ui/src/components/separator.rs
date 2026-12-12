use crate::cn::cn;
use dioxus::prelude::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SeparatorOrientation {
    #[default]
    Horizontal,
    Vertical,
}

#[component]
pub fn Separator(
    #[props(default)] orientation: SeparatorOrientation,
    #[props(default = true)] decorative: bool,
    #[props(default)] label: Option<String>,
    #[props(default)] class: String,
) -> Element {
    let role = if decorative { "none" } else { "separator" };
    let aria_orientation = (!decorative).then_some(match orientation {
        SeparatorOrientation::Horizontal => "horizontal",
        SeparatorOrientation::Vertical => "vertical",
    });

    if let Some(text) = label
        && !text.is_empty()
        && orientation == SeparatorOrientation::Horizontal
    {
        return rsx! {
            div {
                role,
                aria_orientation,
                "data-slot": "separator",
                "data-orientation": "horizontal",
                class: cn(["flex w-full items-center gap-3", class.as_str()]),
                span { class: "h-px flex-1 bg-border" }
                span { class: "shrink-0 text-ui-xs font-medium text-muted-foreground", "{text}" }
                span { class: "h-px flex-1 bg-border" }
            }
        };
    }

    let size_class = match orientation {
        SeparatorOrientation::Horizontal => "h-px w-full shrink-0 bg-border",
        SeparatorOrientation::Vertical => "h-full min-h-4 w-px shrink-0 self-stretch bg-border",
    };
    let orientation_attr = match orientation {
        SeparatorOrientation::Horizontal => "horizontal",
        SeparatorOrientation::Vertical => "vertical",
    };

    rsx! {
        div {
            role,
            aria_orientation,
            "data-slot": "separator",
            "data-orientation": orientation_attr,
            class: cn([size_class, class.as_str()]),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::core::VirtualDom;

    #[component]
    fn SeparatorDemo() -> Element {
        rsx! {
            Separator {}
            Separator { orientation: SeparatorOrientation::Vertical, decorative: false }
            Separator { label: Some("or".to_string()), decorative: false }
        }
    }

    #[test]
    fn separator_renders_orientations_labels_and_roles() {
        let mut dom = VirtualDom::new(SeparatorDemo);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("role=\"none\""), "{html}");
        assert!(html.contains("role=\"separator\""), "{html}");
        assert!(html.contains("aria-orientation=\"vertical\""), "{html}");
        assert!(html.contains("or"), "{html}");
    }
}
