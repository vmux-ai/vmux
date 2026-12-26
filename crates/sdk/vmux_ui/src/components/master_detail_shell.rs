use crate::cn::cn;
use crate::i18n::translate;
use crate::icon::{LineIcon, LineIconView};
use dioxus::prelude::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MasterDetailWidth {
    pub width_px: u32,
    pub min_px: u32,
    pub max_px: u32,
}

impl MasterDetailWidth {
    pub fn clamped_px(self) -> u32 {
        let min = self.min_px.clamp(120, 720);
        let max = self.max_px.clamp(min, 960);
        self.width_px.clamp(min, max)
    }
}

#[component]
pub fn MasterDetailShell(
    sidebar: Element,
    detail: Element,
    #[props(default)] inspector: Option<Element>,
    #[props(default)] header: Option<Element>,
    #[props(default = 280)] sidebar_width: u32,
    #[props(default = 180)] min_sidebar_width: u32,
    #[props(default = 560)] max_sidebar_width: u32,
    #[props(default = 320)] inspector_width: u32,
    #[props(default = 220)] min_inspector_width: u32,
    #[props(default = 600)] max_inspector_width: u32,
    #[props(default = true)] sidebar_open: bool,
    #[props(default = true)] inspector_open: bool,
    #[props(default)] mobile_detail_active: bool,
    #[props(default)] sidebar_label: String,
    #[props(default)] detail_label: String,
    #[props(default)] inspector_label: String,
    #[props(default)] on_toggle_sidebar: Option<EventHandler<bool>>,
    #[props(default)] on_toggle_inspector: Option<EventHandler<bool>>,
    #[props(default)] class: String,
    #[props(default)] sidebar_class: String,
    #[props(default)] detail_class: String,
    #[props(default)] inspector_class: String,
) -> Element {
    let clamped_sidebar = MasterDetailWidth {
        width_px: sidebar_width,
        min_px: min_sidebar_width,
        max_px: max_sidebar_width,
    }
    .clamped_px();
    let clamped_inspector = MasterDetailWidth {
        width_px: inspector_width,
        min_px: min_inspector_width,
        max_px: max_inspector_width,
    }
    .clamped_px();
    let resolved_sidebar_label = if sidebar_label.is_empty() {
        translate("git-shortcut-panels")
    } else {
        sidebar_label
    };
    let resolved_inspector_label = if inspector_label.is_empty() {
        translate("inspector-title")
    } else {
        inspector_label
    };
    let has_inspector = inspector.is_some();
    let show_inspector = has_inspector && inspector_open;
    let sidebar_visibility = if mobile_detail_active {
        "hidden md:flex"
    } else {
        "flex"
    };
    let detail_visibility = if !mobile_detail_active && sidebar_open {
        "hidden md:flex"
    } else {
        "flex"
    };
    let sidebar_style = format!("--vmux-sidebar-width: {clamped_sidebar}px;");
    let inspector_style = format!("--vmux-inspector-width: {clamped_inspector}px;");

    rsx! {
        div {
            "data-vmux-master-detail": "",
            "data-sidebar-open": if sidebar_open { "true" } else { "false" },
            "data-inspector-open": if show_inspector { "true" } else { "false" },
            "data-mobile-view": if mobile_detail_active { "detail" } else { "sidebar" },
            class: cn([
                "flex h-full min-h-0 w-full flex-col overflow-hidden bg-background text-foreground",
                class.as_str(),
            ]),
            if let Some(header_el) = header {
                header {
                    role: "banner",
                    "data-vmux-master-detail-header": "",
                    class: "shrink-0 border-b border-border-subtle bg-card/70",
                    {header_el}
                }
            }
            div { class: "flex min-h-0 flex-1 flex-col overflow-hidden md:flex-row",
                if sidebar_open {
                    aside {
                        role: "complementary",
                        aria_label: "{resolved_sidebar_label}",
                        "data-vmux-master-detail-sidebar": "",
                        style: "{sidebar_style}",
                        class: cn([
                            "vmux-master-detail-sidebar min-h-0 min-w-0 flex-col overflow-hidden border-b border-border-subtle bg-card/50 md:border-b-0 md:border-r",
                            sidebar_visibility,
                            sidebar_class.as_str(),
                        ]),
                        if let Some(handler) = on_toggle_sidebar {
                            div { class: "flex h-8 shrink-0 items-center justify-end border-b border-border-subtle px-2",
                                button {
                                    r#type: "button",
                                    aria_label: translate("common-collapse"),
                                    aria_expanded: "true",
                                    "data-vmux-sidebar-toggle": "",
                                    class: "flex size-6 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-surface-hover hover:text-foreground",
                                    onclick: move |_| handler.call(false),
                                    LineIconView { icon: LineIcon::ChevronLeft, class: "size-3.5".to_string() }
                                }
                            }
                        }
                        div { class: "min-h-0 flex-1 overflow-y-auto", {sidebar} }
                    }
                } else if let Some(handler) = on_toggle_sidebar {
                    div { class: "hidden shrink-0 flex-col items-center border-r border-border-subtle bg-card/40 py-2 px-1 md:flex",
                        button {
                            r#type: "button",
                            aria_label: translate("common-expand"),
                            aria_expanded: "false",
                            "data-vmux-sidebar-toggle": "",
                            class: "flex size-6 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-surface-hover hover:text-foreground",
                            onclick: move |_| handler.call(true),
                            LineIconView { icon: LineIcon::ChevronRight, class: "size-3.5".to_string() }
                        }
                    }
                }
                main {
                    role: "main",
                    aria_label: (!detail_label.is_empty()).then_some(detail_label.as_str()),
                    "data-vmux-master-detail-detail": "",
                    class: cn([
                        "min-h-0 min-w-0 flex-1 flex-col overflow-hidden bg-background",
                        detail_visibility,
                        detail_class.as_str(),
                    ]),
                    {detail}
                }
                if let Some(inspector_el) = inspector {
                    if inspector_open {
                        aside {
                            role: "complementary",
                            aria_label: "{resolved_inspector_label}",
                            "data-vmux-master-detail-inspector": "",
                            style: "{inspector_style}",
                            class: cn([
                                "vmux-master-detail-inspector flex min-h-0 min-w-0 flex-col overflow-hidden border-t border-border-subtle bg-card/50 md:border-t-0 md:border-l",
                                inspector_class.as_str(),
                            ]),
                            if let Some(handler) = on_toggle_inspector {
                                div { class: "flex h-8 shrink-0 items-center justify-start border-b border-border-subtle px-2",
                                    button {
                                        r#type: "button",
                                        aria_label: translate("common-collapse"),
                                        aria_expanded: "true",
                                        "data-vmux-inspector-toggle": "",
                                        class: "flex size-6 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-surface-hover hover:text-foreground",
                                        onclick: move |_| handler.call(false),
                                        LineIconView { icon: LineIcon::ChevronRight, class: "size-3.5".to_string() }
                                    }
                                }
                            }
                            div { class: "min-h-0 flex-1 overflow-y-auto", {inspector_el} }
                        }
                    } else if let Some(handler) = on_toggle_inspector {
                        div { class: "hidden shrink-0 flex-col items-center border-l border-border-subtle bg-card/40 py-2 px-1 md:flex",
                            button {
                                r#type: "button",
                                aria_label: translate("common-expand"),
                                aria_expanded: "false",
                                "data-vmux-inspector-toggle": "",
                                class: "flex size-6 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-surface-hover hover:text-foreground",
                                onclick: move |_| handler.call(true),
                                LineIconView { icon: LineIcon::ChevronLeft, class: "size-3.5".to_string() }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::core::{Event, Mutation, VirtualDom};
    use dioxus_html::{EventData, SerializedHtmlEventConverter, SerializedMouseData};

    #[test]
    fn master_detail_width_clamps_bounds() {
        assert_eq!(
            MasterDetailWidth {
                width_px: 80,
                min_px: 200,
                max_px: 480,
            }
            .clamped_px(),
            200
        );
        assert_eq!(
            MasterDetailWidth {
                width_px: 900,
                min_px: 200,
                max_px: 480,
            }
            .clamped_px(),
            480
        );
        assert_eq!(
            MasterDetailWidth {
                width_px: 300,
                min_px: 200,
                max_px: 480,
            }
            .clamped_px(),
            300
        );
    }

    #[component]
    fn FullShellFixture() -> Element {
        rsx! {
            MasterDetailShell {
                sidebar_width: 310,
                sidebar_label: "Files".to_string(),
                detail_label: "Editor".to_string(),
                inspector_label: "Properties".to_string(),
                mobile_detail_active: true,
                header: Some(rsx! { div { "Top Bar" } }),
                sidebar: rsx! { div { "Sidebar Body" } },
                detail: rsx! { div { "Detail Body" } },
                inspector: Some(rsx! { div { "Inspector Body" } }),
            }
        }
    }

    #[component]
    fn CollapsedSidebarFixture() -> Element {
        rsx! {
            MasterDetailShell {
                sidebar_open: false,
                on_toggle_sidebar: EventHandler::new(|_| {}),
                sidebar: rsx! { div { "Hidden Sidebar" } },
                detail: rsx! { div { "Main Canvas" } },
            }
        }
    }

    #[test]
    fn master_detail_renders_aria_landmarks_and_custom_widths() {
        let mut dom = VirtualDom::new(FullShellFixture);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("role=\"banner\""), "{html}");
        assert!(html.contains("role=\"complementary\""), "{html}");
        assert!(html.contains("aria-label=\"Files\""), "{html}");
        assert!(html.contains("role=\"main\""), "{html}");
        assert!(html.contains("aria-label=\"Editor\""), "{html}");
        assert!(html.contains("aria-label=\"Properties\""), "{html}");
        assert!(html.contains("--vmux-sidebar-width: 310px;"), "{html}");
        assert!(html.contains("data-mobile-view=\"detail\""), "{html}");
        assert!(html.contains("Inspector Body"), "{html}");
    }

    #[test]
    fn master_detail_collapses_sidebar_and_exposes_expand_toggle() {
        let mut dom = VirtualDom::new(CollapsedSidebarFixture);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("data-sidebar-open=\"false\""), "{html}");
        assert!(!html.contains("Hidden Sidebar"), "{html}");
        assert!(html.contains("data-vmux-sidebar-toggle"), "{html}");
        assert!(html.contains("aria-expanded=\"false\""), "{html}");
        assert!(html.contains("Main Canvas"), "{html}");
    }

    #[component]
    fn InteractiveShellFixture() -> Element {
        let mut sidebar_toggled = use_signal(|| String::from("none"));
        let mut inspector_toggled = use_signal(|| String::from("none"));
        rsx! {
            MasterDetailShell {
                sidebar_open: true,
                inspector_open: true,
                on_toggle_sidebar: move |next: bool| sidebar_toggled.set(next.to_string()),
                on_toggle_inspector: move |next: bool| inspector_toggled.set(next.to_string()),
                sidebar: rsx! { div { "Sidebar" } },
                detail: rsx! { div { "Detail" } },
                inspector: Some(rsx! { div { "Inspector" } }),
            }
            div { "sidebar={sidebar_toggled} inspector={inspector_toggled}" }
        }
    }

    #[test]
    fn master_detail_toggle_callbacks_fire_with_next_open_state() {
        dioxus_html::set_event_converter(Box::new(SerializedHtmlEventConverter));
        let mut dom = VirtualDom::new(InteractiveShellFixture);
        let rendered = dom.rebuild_to_vec();
        let click_ids: Vec<_> = rendered
            .edits
            .iter()
            .filter_map(|edit| match edit {
                Mutation::NewEventListener { name, id } if *name == "click" => Some(*id),
                _ => None,
            })
            .collect();
        assert_eq!(click_ids.len(), 2, "expected sidebar and inspector toggles");
        let click = || {
            Event::new(
                EventData::Mouse(SerializedMouseData::default()).into_any(),
                true,
            )
        };
        dom.runtime().handle_event("click", click(), click_ids[0]);
        dom.runtime().handle_event("click", click(), click_ids[1]);
        dom.render_immediate_to_vec();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("sidebar=false inspector=false"), "{html}");
    }
}
