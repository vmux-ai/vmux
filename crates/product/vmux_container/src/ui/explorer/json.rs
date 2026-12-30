use dioxus::prelude::*;
use vmux_ui::components::structured_data_viewer::{StructuredDataViewer, StructuredValue};

#[component]
pub(super) fn JsonBodyView(body: String) -> Element {
    let trimmed = body.trim();
    if (trimmed.starts_with('{') || trimmed.starts_with('['))
        && let Ok(value) = StructuredValue::try_from(trimmed)
    {
        return rsx! {
            StructuredDataViewer {
                value,
                default_expanded_depth: 2,
                class: "min-h-0 flex-1 rounded-none ring-0".to_string(),
            }
        };
    }
    rsx! {
        pre { class: "min-h-0 flex-1 overflow-auto p-3 font-mono text-xs leading-relaxed text-foreground",
            "{body}"
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::core::VirtualDom;

    #[component]
    fn JsonFixture() -> Element {
        rsx! {
            JsonBodyView { body: r#"{"status":"ok","count":2}"#.to_string() }
        }
    }

    #[component]
    fn PlainFixture() -> Element {
        rsx! {
            JsonBodyView { body: "plain text body".to_string() }
        }
    }

    #[test]
    fn json_body_view_uses_structured_viewer_for_json_and_pre_for_plain_text() {
        let mut json_dom = VirtualDom::new(JsonFixture);
        json_dom.rebuild_in_place();
        let json_html = dioxus_ssr::render(&json_dom);
        assert!(
            json_html.contains("data-vmux-structured-data"),
            "{json_html}"
        );
        assert!(json_html.contains("role=\"tree\""), "{json_html}");
        assert!(json_html.contains("$.status"), "{json_html}");

        let mut plain_dom = VirtualDom::new(PlainFixture);
        plain_dom.rebuild_in_place();
        let plain_html = dioxus_ssr::render(&plain_dom);
        assert!(
            !plain_html.contains("data-vmux-structured-data"),
            "{plain_html}"
        );
        assert!(plain_html.contains("<pre"), "{plain_html}");
        assert!(plain_html.contains("plain text body"), "{plain_html}");
    }
}
