use dioxus::prelude::component;
use dioxus::prelude::*;
use vmux_ui::components::structured_data_viewer::{StructuredDataViewer, StructuredValue};

#[component]
pub(super) fn StructuredPayloadView(
    json: String,
    root_label: String,
    #[props(default = 1)] default_expanded_depth: usize,
    #[props(default)] max_height_class: String,
) -> Element {
    if let Ok(value) = StructuredValue::try_from(json.as_str()) {
        return rsx! {
            StructuredDataViewer {
                value,
                root_label,
                default_expanded_depth,
                class: max_height_class,
            }
        };
    }
    rsx! {
        pre { class: "overflow-auto whitespace-pre-wrap rounded-md bg-foreground/[0.03] p-2.5 font-mono text-[10px] leading-4 text-foreground/90 {max_height_class}",
            "{json}"
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::core::VirtualDom;

    #[test]
    fn structured_payload_view_renders_tree_for_json_and_fallback_for_plain_text() {
        let mut json_dom = VirtualDom::new_with_props(
            StructuredPayloadView,
            StructuredPayloadViewProps {
                json: r#"{"active":true,"count":4,"label":"pane"}"#.into(),
                root_label: "PaneState".into(),
                default_expanded_depth: 2,
                max_height_class: "max-h-60".into(),
            },
        );
        json_dom.rebuild_in_place();
        let json_html = dioxus_ssr::render(&json_dom);
        assert!(
            json_html.contains("data-vmux-structured-data"),
            "{json_html}"
        );
        assert!(json_html.contains("role=\"tree\""), "{json_html}");
        assert!(json_html.contains("PaneState.active"), "{json_html}");

        let mut plain_dom = VirtualDom::new_with_props(
            StructuredPayloadView,
            StructuredPayloadViewProps {
                json: "<redacted>".into(),
                root_label: "Secret".into(),
                default_expanded_depth: 1,
                max_height_class: "max-h-60".into(),
            },
        );
        plain_dom.rebuild_in_place();
        let plain_html = dioxus_ssr::render(&plain_dom);
        assert!(
            !plain_html.contains("data-vmux-structured-data"),
            "{plain_html}"
        );
        assert!(plain_html.contains("<pre"), "{plain_html}");
        assert!(plain_html.contains("redacted"), "{plain_html}");
    }
}
