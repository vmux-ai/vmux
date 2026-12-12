use dioxus::prelude::*;
use vmux_api::BuiltinIcon;
use vmux_ui::components::breadcrumb::{
    BreadcrumbDropdown, BreadcrumbOption, BreadcrumbOptionIcon, BreadcrumbSeparator, Breadcrumbs,
};
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::components::dropdown::{DropdownOpenMode, DropdownOption};

use self::annotations::AnnotationsPreview;
use self::gallery::{LocalizationPreview, ThemesPreview, UiGalleryPreview};
use self::workspace::CommandBarPreview;
pub use self::workspace::MultiWindowStage;

mod annotations;
mod gallery;
mod workspace;

fn space_options() -> Vec<BreadcrumbOption> {
    vec![
        BreadcrumbOption {
            label: "Product Release".into(),
            value: "Product Release".into(),
            identity_seed: "product-release".into(),
            icon_url: String::new(),
            icon: None,
        },
        BreadcrumbOption {
            label: "Research".into(),
            value: "Research".into(),
            identity_seed: "research".into(),
            icon_url: String::new(),
            icon: None,
        },
        BreadcrumbOption {
            label: "Vmux Dev".into(),
            value: "Vmux Dev".into(),
            identity_seed: "vmux-dev".into(),
            icon_url: String::new(),
            icon: None,
        },
    ]
}

fn surface_options() -> Vec<BreadcrumbOption> {
    vec![
        BreadcrumbOption {
            label: "Knowledge".into(),
            value: "Knowledge".into(),
            identity_seed: String::new(),
            icon_url: String::new(),
            icon: Some(BuiltinIcon::Brain),
        },
        BreadcrumbOption {
            label: "Code".into(),
            value: "Code".into(),
            identity_seed: String::new(),
            icon_url: String::new(),
            icon: Some(BuiltinIcon::Code),
        },
        BreadcrumbOption {
            label: "Git".into(),
            value: "Git".into(),
            identity_seed: String::new(),
            icon_url: String::new(),
            icon: Some(BuiltinIcon::GitBranch),
        },
        BreadcrumbOption {
            label: "Tasks".into(),
            value: "Tasks".into(),
            identity_seed: String::new(),
            icon_url: String::new(),
            icon: Some(BuiltinIcon::ListTodo),
        },
    ]
}

fn page_options(surface: &str) -> Vec<BreadcrumbOption> {
    let entries: &[(&str, BuiltinIcon)] = match surface {
        "Code" => &[
            ("src/router.rs", BuiltinIcon::Code),
            ("src/cache.rs", BuiltinIcon::Code),
            ("src/main.rs", BuiltinIcon::Code),
        ],
        "Git" => &[
            ("feat/retry-policy", BuiltinIcon::GitBranch),
            ("main", BuiltinIcon::GitCommit),
        ],
        "Tasks" => &[
            ("Sprint 14", BuiltinIcon::ListTodo),
            ("Backlog", BuiltinIcon::ListTodo),
        ],
        _ => &[
            ("workspace-checklist.md", BuiltinIcon::Brain),
            ("lisbon-weekend.md", BuiltinIcon::Brain),
            ("macbook-ai-shortlist.md", BuiltinIcon::Brain),
        ],
    };
    entries
        .iter()
        .map(|(label, icon)| BreadcrumbOption {
            label: (*label).into(),
            value: (*label).into(),
            identity_seed: String::new(),
            icon_url: String::new(),
            icon: Some(*icon),
        })
        .collect()
}

#[component]
pub fn LiveFeatureComponent(name: String, active_step: usize) -> Element {
    match name.as_str() {
        "header-breadcrumb" => rsx! { HeaderBreadcrumbPreview {} },
        "ui-gallery" => rsx! { UiGalleryPreview {} },
        "themes" => rsx! { ThemesPreview {} },
        "localization" => rsx! { LocalizationPreview {} },
        "command-bar" => rsx! { CommandBarPreview {} },
        "annotations" => rsx! { AnnotationsPreview { active_step } },
        _ => rsx! {},
    }
}

#[component]
fn HeaderBreadcrumbPreview() -> Element {
    let mut space = use_signal(|| "Product Release".to_string());
    let mut surface = use_signal(|| "Knowledge".to_string());
    let mut page = use_signal(|| "workspace-checklist.md".to_string());
    let mut open_menu = use_signal(|| Option::<&'static str>::None);
    let mut active_leaf = use_signal(|| true);
    let mut disabled = use_signal(|| false);

    let spaces = space_options();
    let surfaces = surface_options();
    let pages = page_options(&surface());
    let current_space_opt = spaces
        .iter()
        .find(|o| o.value == space())
        .cloned()
        .unwrap_or_else(|| spaces[0].clone());
    let current_surface_opt = surfaces
        .iter()
        .find(|o| o.value == surface())
        .cloned()
        .unwrap_or_else(|| surfaces[0].clone());

    rsx! {
        div { class: "rounded-2xl border border-border bg-surface/60",
            div { class: "flex min-h-[11rem] items-center justify-start px-6 py-10",
                fieldset { disabled: disabled(), class: "min-w-0",
                    Breadcrumbs {
                        BreadcrumbDropdown {
                            label: space(),
                            open: open_menu() == Some("space"),
                            open_mode: DropdownOpenMode::Click,
                            on_open_change: move |next: bool| {
                                if next {
                                    open_menu.set(Some("space"));
                                } else if open_menu() == Some("space") {
                                    open_menu.set(None);
                                }
                            },
                            leading: rsx! {
                                BreadcrumbOptionIcon {
                                    option: current_space_opt,
                                    class: "size-4 shrink-0".to_string(),
                                }
                            },
                            for option in spaces {
                                {
                                    let opt_val = option.value.clone();
                                    let selected = space() == option.value;
                                    rsx! {
                                        DropdownOption {
                                            key: "{option.value}",
                                            label: option.label.clone(),
                                            selected,
                                            leading: rsx! {
                                                BreadcrumbOptionIcon {
                                                    option,
                                                    class: "size-3.5 shrink-0".to_string(),
                                                }
                                            },
                                            onclick: move |_| {
                                                space.set(opt_val.clone());
                                                open_menu.set(None);
                                            },
                                        }
                                    }
                                }
                            }
                        }
                        BreadcrumbSeparator {}
                        BreadcrumbDropdown {
                            label: surface(),
                            open: open_menu() == Some("surface"),
                            open_mode: DropdownOpenMode::Click,
                            on_open_change: move |next: bool| {
                                if next {
                                    open_menu.set(Some("surface"));
                                } else if open_menu() == Some("surface") {
                                    open_menu.set(None);
                                }
                            },
                            leading: rsx! {
                                BreadcrumbOptionIcon {
                                    option: current_surface_opt,
                                    class: "size-3.5 shrink-0".to_string(),
                                }
                            },
                            for option in surfaces {
                                {
                                    let opt_val = option.value.clone();
                                    let selected = surface() == option.value;
                                    rsx! {
                                        DropdownOption {
                                            key: "{option.value}",
                                            label: option.label.clone(),
                                            selected,
                                            leading: rsx! {
                                                BreadcrumbOptionIcon {
                                                    option,
                                                    class: "size-3.5 shrink-0".to_string(),
                                                }
                                            },
                                            onclick: move |_| {
                                                let first_page = page_options(&opt_val)
                                                    .first()
                                                    .map(|o| o.value.clone())
                                                    .unwrap_or_default();
                                                surface.set(opt_val.clone());
                                                page.set(first_page);
                                                open_menu.set(None);
                                            },
                                        }
                                    }
                                }
                            }
                        }
                        BreadcrumbSeparator {}
                        BreadcrumbDropdown {
                            label: page(),
                            open: open_menu() == Some("page"),
                            open_mode: DropdownOpenMode::Click,
                            active: active_leaf(),
                            on_open_change: move |next: bool| {
                                if next {
                                    open_menu.set(Some("page"));
                                } else if open_menu() == Some("page") {
                                    open_menu.set(None);
                                }
                            },
                            for option in pages {
                                {
                                    let opt_val = option.value.clone();
                                    let selected = page() == option.value;
                                    rsx! {
                                        DropdownOption {
                                            key: "{option.value}",
                                            label: option.label.clone(),
                                            selected,
                                            leading: rsx! {
                                                BreadcrumbOptionIcon {
                                                    option,
                                                    class: "size-3.5 shrink-0".to_string(),
                                                }
                                            },
                                            onclick: move |_| {
                                                page.set(opt_val.clone());
                                                open_menu.set(None);
                                            },
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            div { class: "flex flex-wrap items-center gap-x-5 gap-y-2 border-t border-border px-5 py-3 text-xs",
                div { class: "flex items-center gap-1.5",
                    span { class: "font-mono text-[11px] text-text-faint", "surface" }
                    for name in ["Knowledge", "Code", "Git", "Tasks"] {
                        Button {
                            key: "{name}",
                            variant: if surface() == name { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
                            size: ButtonSize::Xs,
                            onclick: move |_| {
                                let first_page = page_options(name)
                                    .first()
                                    .map(|o| o.value.clone())
                                    .unwrap_or_default();
                                surface.set(name.to_string());
                                page.set(first_page);
                                open_menu.set(None);
                            },
                            "{name}"
                        }
                    }
                }
                div { class: "flex items-center gap-1.5",
                    span { class: "font-mono text-[11px] text-text-faint", "active" }
                    Button {
                        variant: if active_leaf() { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
                        size: ButtonSize::Xs,
                        onclick: move |_| active_leaf.set(!active_leaf()),
                        if active_leaf() { "true" } else { "false" }
                    }
                }
                div { class: "flex items-center gap-1.5",
                    span { class: "font-mono text-[11px] text-text-faint", "disabled" }
                    Button {
                        variant: if disabled() { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
                        size: ButtonSize::Xs,
                        aria_pressed: disabled(),
                        onclick: move |_| {
                            let next = !disabled();
                            disabled.set(next);
                            if next {
                                open_menu.set(None);
                            }
                        },
                        if disabled() { "true" } else { "false" }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use dioxus::core::{Event, Mutation};
    use dioxus_html::{
        Code, EventData, Location, Modifiers, SerializedCompositionData,
        SerializedHtmlEventConverter, SerializedKeyboardData, SerializedMouseData,
    };
    use vmux_ui::transport::event_listener::EventListenerError;
    use vmux_ui::transport::{BytesListener, HostBinding, PageHost};

    use super::*;

    fn render_live(name: &'static str) -> String {
        let mut dom = VirtualDom::new_with_props(
            LiveFeatureComponent,
            LiveFeatureComponentProps {
                name: name.to_string(),
                active_step: 0,
            },
        );
        dom.rebuild_in_place();
        dioxus_ssr::render(&dom)
    }

    #[test]
    fn live_component_previews_render_real_vmux_ui_controls() {
        let breadcrumb = render_live("header-breadcrumb");
        assert!(breadcrumb.contains("Product Release"));
        assert!(breadcrumb.contains("workspace-checklist.md"));

        let gallery = render_live("ui-gallery");
        assert!(gallery.contains("Primary"));
        assert!(gallery.contains("Destructive"));
        assert!(gallery.contains("role=\"switch\""));
        assert!(gallery.contains("role=\"checkbox\""));

        let themes = render_live("themes");
        assert!(themes.contains("vmux-theme-scope"));
        assert!(themes.contains("data-preset=\"studio-dusk\""));
        assert!(themes.contains("Sakura"));
        assert!(themes.contains("Ocean"));

        let localization = render_live("localization");
        assert!(localization.contains("data-slot=\"form-field\""));
        assert!(localization.contains("日本語"));
        assert!(localization.contains("العربية"));

        let command_bar = render_live("command-bar");
        assert!(command_bar.contains("data-vmux-command-palette"));
        assert!(command_bar.contains("Open Git Review"));
        assert!(command_bar.contains("/compare-sessions"));

        let annotations = render_live("annotations");
        assert!(annotations.contains("data-vmux-annotations-preview"));
        assert!(annotations.contains("data-vmux-dropdown-root"));
        assert!(annotations.contains("Increase CTA contrast"));
        assert!(annotations.contains("Cap exponential backoff"));

        let localization = render_live("localization");
        assert!(localization.contains("English"));
        assert!(localization.contains("日本語"));
        assert!(localization.contains("العربية"));
        assert!(!localization.contains("schema-language"));
        assert!(!localization.contains("start-title"));
        assert!(!localization.contains("common-save"));
        assert!(!localization.contains("common-reset"));

        let mut diff_dom = VirtualDom::new_with_props(
            LiveFeatureComponent,
            LiveFeatureComponentProps {
                name: "annotations".to_string(),
                active_step: 1,
            },
        );
        diff_dom.rebuild_in_place();
        let diff_annotations = dioxus_ssr::render(&diff_dom);
        assert!(diff_annotations.contains("src/router.rs"));

        let mut dom = VirtualDom::new(MultiWindowStage);
        dom.rebuild_in_place();
        let multi = dioxus_ssr::render(&dom);
        assert!(multi.contains("data-multi-window-stage"));
        assert!(multi.contains("/screenshots/layout-panes.png"));
        assert!(multi.contains("/screenshots/feature-knowledge.png"));
    }

    #[test]
    fn command_bar_preview_handles_ime_and_keyboard_navigation() {
        dioxus_html::set_event_converter(Box::new(SerializedHtmlEventConverter));
        let mut dom = VirtualDom::new(workspace::CommandBarPreview);
        let initial = dom.rebuild_to_vec();
        let input_id = initial
            .edits
            .iter()
            .find_map(|edit| match edit {
                Mutation::NewEventListener { name, id } if *name == "compositionstart" => Some(*id),
                _ => None,
            })
            .expect("command palette input must attach compositionstart");

        let send_key = |dom: &mut VirtualDom, key: Key, code: Code, is_composing: bool| {
            let data = EventData::Keyboard(SerializedKeyboardData::new(
                key,
                code,
                Location::Standard,
                false,
                Modifiers::empty(),
                is_composing,
            ));
            dom.runtime()
                .handle_event("keydown", Event::new(data.into_any(), true), input_id);
            dom.render_immediate_to_vec();
        };

        let comp = EventData::Composition(
            ron::from_str::<SerializedCompositionData>(r#"(data: "nihon")"#).unwrap(),
        );
        dom.runtime().handle_event(
            "compositionstart",
            Event::new(comp.into_any(), true),
            input_id,
        );
        send_key(&mut dom, Key::ArrowDown, Code::ArrowDown, true);
        send_key(&mut dom, Key::Enter, Code::Enter, true);
        let during_ime = dioxus_ssr::render(&dom);
        assert!(during_ime.contains("selected: vmux://git/"));

        let comp_end = EventData::Composition(
            ron::from_str::<SerializedCompositionData>(r#"(data: "日本")"#).unwrap(),
        );
        dom.runtime().handle_event(
            "compositionend",
            Event::new(comp_end.into_any(), true),
            input_id,
        );
        send_key(&mut dom, Key::Enter, Code::Enter, false);
        assert!(dioxus_ssr::render(&dom).contains("selected: vmux://git/"));

        send_key(&mut dom, Key::ArrowDown, Code::ArrowDown, false);
        send_key(&mut dom, Key::Enter, Code::Enter, false);
        let after_down_enter = dioxus_ssr::render(&dom);
        assert!(
            after_down_enter.contains("selected: vmux://knowledge/"),
            "{after_down_enter}"
        );

        send_key(&mut dom, Key::Escape, Code::Escape, false);
        send_key(&mut dom, Key::ArrowUp, Code::ArrowUp, false);
        send_key(&mut dom, Key::Enter, Code::Enter, false);
        let wrapped = dioxus_ssr::render(&dom);
        assert!(wrapped.contains("selected: workflow:note"), "{wrapped}");
    }

    #[test]
    fn header_breadcrumb_preview_click_invokes_page_host_and_disable_resets_menu() {
        struct SpyHost {
            shown: Rc<RefCell<Vec<String>>>,
        }

        impl PageHost for SpyHost {
            fn send(&self, _id: &str, _bytes: &[u8]) -> Result<(), EventListenerError> {
                Ok(())
            }

            fn listen(
                &self,
                _id: &str,
                _on_bytes: BytesListener,
            ) -> Result<(), EventListenerError> {
                Ok(())
            }

            fn show_dropdown_popover(&self, element_id: &str) {
                self.shown.borrow_mut().push(element_id.to_string());
            }
        }

        dioxus_html::set_event_converter(Box::new(SerializedHtmlEventConverter));
        let shown = Rc::new(RefCell::new(Vec::new()));
        let mut dom = VirtualDom::new(HeaderBreadcrumbPreview);
        dom.provide_root_context(HostBinding(Rc::new(SpyHost {
            shown: Rc::clone(&shown),
        })));
        let initial = dom.rebuild_to_vec();

        let trigger_id = initial
            .edits
            .iter()
            .find_map(|edit| match edit {
                Mutation::SetAttribute {
                    name: "aria-expanded",
                    id,
                    ..
                } => Some(*id),
                _ => None,
            })
            .expect("breadcrumb dropdown trigger must exist");

        let click = |dom: &mut VirtualDom, id| {
            let data = EventData::Mouse(SerializedMouseData::default());
            dom.runtime()
                .handle_event("click", Event::new(data.into_any(), true), id);
            dom.render_immediate_to_vec()
        };

        let opened = click(&mut dom, trigger_id);
        let html_open = dioxus_ssr::render(&dom);
        assert!(
            html_open.contains("aria-expanded=true")
                || html_open.contains("aria-expanded=\"true\""),
            "{html_open}"
        );

        let popup_mounted = opened.edits.iter().find_map(|edit| match edit {
            Mutation::NewEventListener { name, id } if *name == "mounted" => Some(*id),
            _ => None,
        });
        assert!(
            popup_mounted.is_some(),
            "opening breadcrumb dropdown must render mounted popover"
        );

        let disable_btn = initial
            .edits
            .iter()
            .find_map(|edit| match edit {
                Mutation::SetAttribute {
                    name: "aria-pressed",
                    id,
                    ..
                } => Some(*id),
                _ => None,
            })
            .expect("disabled toggle button must exist");
        click(&mut dom, disable_btn);
        let html_disabled = dioxus_ssr::render(&dom);
        assert!(
            html_disabled.contains("<fieldset disabled") || html_disabled.contains("disabled=true"),
            "{html_disabled}"
        );
        assert!(
            !html_disabled.contains("aria-expanded=true")
                && !html_disabled.contains("aria-expanded=\"true\""),
            "{html_disabled}"
        );
    }
}
