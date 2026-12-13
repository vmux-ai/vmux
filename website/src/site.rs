use dioxus::prelude::*;
use dioxus_primitives::toast::{ToastOptions, use_toast};

use crate::Route;
use crate::hooks::{
    open_vmux_deep_link, schedule_after_ms, use_clipboard_copy, use_copy_link, use_dmg_download,
    use_is_mac,
};
use crate::i18n::{self, Locale, t};

pub const GITHUB_URL: &str = "https://github.com/vmux-ai/vmux";
pub const LICENSE_URL: &str = "https://github.com/vmux-ai/vmux/blob/main/LICENSE";
pub const ARCHITECTURE_URL: &str =
    "https://github.com/vmux-ai/vmux/blob/main/docs/dx/architecture.md";
pub const FRAMEWORK_DOCS_URL: &str = "https://github.com/vmux-ai/vmux/tree/main/docs/dx/framework";
pub const INSTALL_CMD: &str = "curl -fsSL https://vmux.ai/install | sh";
pub const SIDEBAR_LINK_ACTIVE: &str = "action-spring group flex items-center gap-2.5 rounded-lg bg-text/[0.08] px-3 py-1.5 text-sm font-medium text-text no-underline active:scale-[0.99]";
pub const SIDEBAR_LINK_IDLE: &str = "action-spring group flex items-center gap-2.5 rounded-lg px-3 py-1.5 text-sm text-text-muted no-underline hover:bg-text/[0.05] hover:text-text active:scale-[0.99]";

pub fn related_link_label_for(locale: i18n::Locale, href: &str, fallback: &str) -> String {
    let key = if href == "/ui" {
        Some("ui-title".to_string())
    } else if let Some(slug) = href.strip_prefix("/features#") {
        Some(format!("feat-{slug}-title"))
    } else if let Some(slug) = href.strip_prefix("/use-cases#") {
        Some(format!("demo-{slug}-title"))
    } else {
        href.strip_prefix("/sdk#")
            .or_else(|| href.strip_prefix("/framework#"))
            .map(|slug| format!("fw-nav-{slug}"))
    };
    if let Some(key) = key {
        let translated = locale.lookup(&key);
        if !translated.is_empty() {
            return translated.to_string();
        }
    }
    fallback.to_string()
}

pub fn related_link_label(href: &str, fallback: &str) -> String {
    related_link_label_for(i18n::current_locale(), href, fallback)
}

#[component]
pub fn BrandMark() -> Element {
    rsx! {
        svg {
            class: "h-5 w-5 shrink-0 transition-transform duration-200 group-hover:scale-105",
            view_box: "0 0 100 100",
            fill: "none",
            "aria-hidden": "true",
            path {
                d: "M94 14 C84 34 69 61 55 86 C51 92 43 90 43 82 C52 59 64 35 73 17 C78 9 89 8 94 14 Z",
                fill: "currentColor",
                opacity: "0.65",
            }
            path {
                d: "M6 17 C16 6 33 8 39 21 L57 81 C58 89 49 95 41 89 C29 67 18 40 11 26 C9 21 4 19 6 17 Z",
                fill: "currentColor",
            }
        }
    }
}

#[component]
pub fn SiteNav() -> Element {
    let route = use_route::<Route>();
    let current = i18n::current_locale();
    let mobile_menu = crate::hooks::use_popup("mobile-nav-root");
    let use_cases_active = route.is_use_cases();
    let features_active = route.is_features() || route.is_products();
    let framework_active = route.is_framework();
    let ui_active = route.is_ui();
    let active_pill = "action-spring rounded-full bg-text/[0.1] px-3 py-1 text-text no-underline active:scale-[0.97]";
    let idle_pill = "action-spring rounded-full px-3 py-1 text-text-muted no-underline hover:bg-text/[0.06] hover:text-text active:scale-[0.97]";
    let mobile_row_active = "flex items-center justify-between rounded-xl bg-text/[0.08] px-3.5 py-2.5 text-sm font-medium text-text no-underline";
    let mobile_row_idle = "flex items-center justify-between rounded-xl px-3.5 py-2.5 text-sm font-medium text-text-muted no-underline hover:bg-text/[0.05] hover:text-text";

    rsx! {
        header { class: "pointer-events-none sticky top-0 z-40 px-4 pt-3 sm:px-6 sm:pt-4",
            div { id: "mobile-nav-root", class: "pointer-events-auto mx-auto max-w-4xl",
                nav { class: "flex h-12 items-center justify-between rounded-full border border-border-strong/70 bg-surface/80 px-3 pl-4 text-sm shadow-[0_8px_32px_rgba(0,0,0,0.18)] backdrop-blur-xl transition-all duration-300 hover:border-border-strong sm:h-13 sm:px-4",
                    div { class: "flex items-center gap-3 sm:gap-4",
                        Link {
                            class: "group action-spring flex items-center gap-2 rounded-full py-1 pr-2 font-semibold tracking-tight text-text no-underline active:scale-[0.97]",
                            to: Route::home(current),
                            onclick: move |_| mobile_menu.close(),
                            BrandMark {}
                            "Vmux"
                        }
                        div { class: "hidden items-center gap-1 sm:flex",
                            Link {
                                class: if use_cases_active { active_pill } else { idle_pill },
                                to: Route::use_cases(current),
                                "{t(\"nav-use-cases\")}"
                            }
                            Link {
                                class: if features_active { active_pill } else { idle_pill },
                                to: Route::features(current),
                                "{t(\"nav-features\")}"
                            }
                            Link {
                                class: if framework_active { active_pill } else { idle_pill },
                                to: Route::framework(current),
                                "{t(\"nav-framework\")}"
                            }
                            Link {
                                class: if ui_active { active_pill } else { idle_pill },
                                to: Route::ui(current),
                                "{t(\"nav-ui\")}"
                            }
                            a {
                                class: "{idle_pill}",
                                href: GITHUB_URL,
                                target: "_blank",
                                rel: "noopener noreferrer",
                                "{t(\"nav-github\")}"
                            }
                        }
                    }
                    div { class: "flex items-center gap-1.5 sm:gap-2",
                        crate::theme::ThemePicker {}
                        LanguagePicker { compact: true }
                        div { class: "hidden sm:block",
                            DownloadButton { compact: true }
                        }
                        button {
                            r#type: "button",
                            "data-mobile-nav-toggle": "",
                            aria_label: "Toggle navigation menu",
                            aria_expanded: if mobile_menu.is_open() { "true" } else { "false" },
                            class: "inline-flex size-8 cursor-pointer items-center justify-center rounded-full border border-border bg-bg/70 text-text transition-colors hover:border-border-strong sm:hidden",
                            onclick: move |_| mobile_menu.toggle(),
                            if mobile_menu.is_open() {
                                svg {
                                    class: "size-4",
                                    view_box: "0 0 24 24",
                                    fill: "none",
                                    stroke: "currentColor",
                                    stroke_width: "2",
                                    stroke_linecap: "round",
                                    stroke_linejoin: "round",
                                    "aria-hidden": "true",
                                    line { x1: "18", y1: "6", x2: "6", y2: "18" }
                                    line { x1: "6", y1: "6", x2: "18", y2: "18" }
                                }
                            } else {
                                svg {
                                    class: "size-4",
                                    view_box: "0 0 24 24",
                                    fill: "none",
                                    stroke: "currentColor",
                                    stroke_width: "2",
                                    stroke_linecap: "round",
                                    stroke_linejoin: "round",
                                    "aria-hidden": "true",
                                    line { x1: "4", y1: "7", x2: "20", y2: "7" }
                                    line { x1: "4", y1: "12", x2: "20", y2: "12" }
                                    line { x1: "4", y1: "17", x2: "20", y2: "17" }
                                }
                            }
                        }
                    }
                }
                if mobile_menu.is_open() {
                    div { class: "mt-2 flex flex-col gap-1 rounded-2xl border border-border-strong bg-surface/95 p-2 shadow-xl backdrop-blur-xl sm:hidden",
                        Link {
                            class: if use_cases_active { mobile_row_active } else { mobile_row_idle },
                            to: Route::use_cases(current),
                            onclick: move |_| mobile_menu.close(),
                            "{t(\"nav-use-cases\")}"
                        }
                        Link {
                            class: if features_active { mobile_row_active } else { mobile_row_idle },
                            to: Route::features(current),
                            onclick: move |_| mobile_menu.close(),
                            "{t(\"nav-features\")}"
                        }
                        Link {
                            class: if framework_active { mobile_row_active } else { mobile_row_idle },
                            to: Route::framework(current),
                            onclick: move |_| mobile_menu.close(),
                            "{t(\"nav-framework\")}"
                        }
                        Link {
                            class: if ui_active { mobile_row_active } else { mobile_row_idle },
                            to: Route::ui(current),
                            onclick: move |_| mobile_menu.close(),
                            "{t(\"nav-ui\")}"
                        }
                        a {
                            class: "{mobile_row_idle}",
                            href: GITHUB_URL,
                            target: "_blank",
                            rel: "noopener noreferrer",
                            onclick: move |_| mobile_menu.close(),
                            "{t(\"nav-github\")} ↗"
                        }
                        div { class: "border-t border-border px-2 pt-2 pb-1",
                            DownloadButton {}
                        }
                    }
                }
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct DeepLinkPromptState {
    pub visible: bool,
    pub epoch: u64,
}

pub fn provide_deep_link_prompt() -> Signal<DeepLinkPromptState> {
    let state = use_signal(|| DeepLinkPromptState {
        visible: false,
        epoch: 0,
    });
    use_context_provider(move || state)
}

#[component]
pub fn DeepLinkPromptToast() -> Element {
    let Some(mut state) = try_use_context::<Signal<DeepLinkPromptState>>() else {
        return rsx! {};
    };
    if !state().visible {
        return rsx! {};
    }
    rsx! {
        div {
            role: "status",
            aria_live: "polite",
            class: "animate-panel-reveal fixed bottom-4 right-4 z-40 flex w-[22rem] max-w-[calc(100vw-2rem)] flex-col gap-3 rounded-xl border border-border-strong bg-surface/95 p-4 shadow-xl backdrop-blur-md",
            div { class: "flex items-start justify-between gap-3",
                div { class: "min-w-0 flex-1",
                    p { class: "text-sm font-semibold text-text",
                        "{t(\"toast-opening-vmux-title\")}"
                    }
                    p { class: "mt-0.5 text-xs leading-relaxed text-text-muted",
                        "{t(\"toast-opening-vmux-desc\")}"
                    }
                }
                button {
                    r#type: "button",
                    aria_label: "Close",
                    class: "inline-flex h-6 w-6 shrink-0 cursor-pointer items-center justify-center rounded-md text-text-muted hover:bg-text/[0.08] hover:text-text",
                    onclick: move |_| {
                        let next_epoch = state().epoch.wrapping_add(1);
                        state.set(DeepLinkPromptState {
                            visible: false,
                            epoch: next_epoch,
                        });
                    },
                    svg {
                        class: "h-3.5 w-3.5",
                        view_box: "0 0 24 24",
                        fill: "none",
                        stroke: "currentColor",
                        stroke_width: "2",
                        stroke_linecap: "round",
                        stroke_linejoin: "round",
                        "aria-hidden": "true",
                        line { x1: "18", y1: "6", x2: "6", y2: "18" }
                        line { x1: "6", y1: "6", x2: "18", y2: "18" }
                    }
                }
            }
            div { class: "flex items-center gap-2",
                DownloadButton { compact: true }
            }
        }
    }
}

#[component]
pub fn TryInVmuxButton(url: String) -> Element {
    let toast = use_toast();
    let prompt = try_use_context::<Signal<DeepLinkPromptState>>();
    rsx! {
        button {
            r#type: "button",
            class: "vmux-primary-action action-spring inline-flex shrink-0 cursor-pointer items-center gap-1 rounded-full px-3 py-1 font-sans text-xs font-medium opacity-0 pointer-events-none transition-opacity duration-150 group-hover/try:opacity-100 group-hover/try:pointer-events-auto group-focus-within/try:opacity-100 group-focus-within/try:pointer-events-auto focus:opacity-100 focus:pointer-events-auto hover:-translate-y-0.5 focus:outline-none focus-visible:ring-1 focus-visible:ring-text/50 active:translate-y-0 active:scale-[0.96]",
            onclick: move |_| {
                if !open_vmux_deep_link(&url) {
                    if let Some(mut slot) = prompt {
                        let next_epoch = slot().epoch.wrapping_add(1);
                        slot.set(DeepLinkPromptState {
                            visible: true,
                            epoch: next_epoch,
                        });
                        schedule_after_ms(8000, move || {
                            if slot.try_peek().is_ok_and(|cur| cur.epoch == next_epoch) {
                                let _ = slot.try_write().map(|mut cur| cur.visible = false);
                            }
                        });
                    } else {
                        toast.info(
                            t("toast-opening-vmux-title").to_string(),
                            ToastOptions::new().description(t("toast-opening-vmux-desc")),
                        );
                    }
                }
            },
            "{t(\"uc-try-in-vmux\")} →"
        }
    }
}

pub fn run_prompt_deep_link(prompt: &str) -> String {
    let mut out = String::with_capacity(prompt.len() + 24);
    out.push_str("vmux://run?prompt=");
    for byte in prompt.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push('%');
            let digits = b"0123456789ABCDEF";
            out.push(digits[(byte >> 4) as usize] as char);
            out.push(digits[(byte & 0x0f) as usize] as char);
        }
    }
    out
}

#[component]
pub fn CopyButton(
    text: String,
    toast_message: String,
    #[props(default = false)] overlay: bool,
    #[props(default = false)] dark_surface: bool,
) -> Element {
    let toast = use_toast();
    let copy = use_clipboard_copy();
    let mut copied = use_signal(|| false);
    let mut epoch = use_signal(|| 0u64);
    let is_copied = copied();
    let base = if is_copied {
        if dark_surface {
            "action-spring animate-pill-pop inline-flex shrink-0 items-center gap-1.5 rounded-full border border-[#818cf8]/60 bg-[#1b1e24]/95 px-2.5 py-1 font-sans text-xs font-medium text-[#a5b4fc] shadow-md backdrop-blur-md active:scale-[0.95]"
        } else {
            "action-spring animate-pill-pop inline-flex shrink-0 items-center gap-1.5 rounded-full border border-link/60 bg-bg/90 px-2.5 py-1 font-sans text-xs font-medium text-link shadow-md backdrop-blur-md active:scale-[0.95]"
        }
    } else if dark_surface {
        "action-spring inline-flex shrink-0 items-center gap-1.5 rounded-full border border-white/15 bg-white/[0.08] px-2.5 py-1 font-sans text-xs font-medium text-[#e5e7eb] backdrop-blur-md hover:border-white/30 hover:bg-white/[0.16] hover:text-white active:scale-[0.95]"
    } else if overlay {
        "action-spring inline-flex shrink-0 items-center gap-1.5 rounded-full border border-border-strong bg-bg/85 px-2.5 py-1 font-sans text-xs font-medium text-text-muted shadow-md backdrop-blur-md hover:border-text-muted hover:bg-surface-hover hover:text-text active:scale-[0.95]"
    } else {
        "action-spring inline-flex shrink-0 items-center gap-1.5 rounded-full border border-border-strong bg-bg px-2.5 py-1 font-sans text-xs font-medium text-text hover:border-text-muted hover:bg-surface-hover active:scale-[0.95]"
    };
    let visibility = if overlay {
        if is_copied {
            "absolute right-3 top-3 z-10 opacity-100 translate-y-0 pointer-events-auto"
        } else {
            "absolute right-3 top-3 z-10 opacity-0 translate-y-0.5 pointer-events-none group-hover:opacity-100 group-hover:translate-y-0 group-hover:pointer-events-auto group-focus-within:opacity-100 group-focus-within:translate-y-0 group-focus-within:pointer-events-auto focus:opacity-100 focus:pointer-events-auto"
        }
    } else if is_copied {
        "opacity-100 pointer-events-auto"
    } else {
        "opacity-0 pointer-events-none group-hover:opacity-100 group-hover:pointer-events-auto group-focus-within:opacity-100 group-focus-within:pointer-events-auto focus:opacity-100 focus:pointer-events-auto"
    };
    let class = if visibility.is_empty() {
        base.to_string()
    } else {
        format!("{visibility} {base}")
    };

    rsx! {
        button {
            r#type: "button",
            class: "{class}",
            onclick: move |_| {
                copy(text.clone());
                toast.success(toast_message.clone(), ToastOptions::new());
                let next_epoch = epoch() + 1;
                epoch.set(next_epoch);
                copied.set(true);
                schedule_after_ms(1800, move || {
                    if epoch.try_peek().is_ok_and(|current| *current == next_epoch) {
                        let _ = copied.try_write().map(|mut state| *state = false);
                    }
                });
            },
            if is_copied {
                svg {
                    width: "12",
                    height: "12",
                    view_box: "0 0 24 24",
                    fill: "none",
                    stroke: "currentColor",
                    stroke_width: "2.5",
                    stroke_linecap: "round",
                    stroke_linejoin: "round",
                    path { d: "M20 6 9 17l-5-5" }
                }
                "{t(\"ui-copied\")}"
            } else {
                svg {
                    width: "12",
                    height: "12",
                    view_box: "0 0 24 24",
                    fill: "none",
                    stroke: "currentColor",
                    stroke_width: "2",
                    stroke_linecap: "round",
                    stroke_linejoin: "round",
                    rect { x: "9", y: "9", width: "13", height: "13", rx: "2", ry: "2" }
                    path { d: "M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1" }
                }
                "{t(\"ui-copy\")}"
            }
        }
    }
}

#[component]
pub fn SectionAnchorButton(id: String) -> Element {
    let mut copied = use_signal(|| false);
    let mut epoch = use_signal(|| 0u32);
    let copy_link = use_copy_link();
    let toast = use_toast();
    let is_copied = copied();
    let click_id = id.clone();

    rsx! {
        a {
            href: "#{id}",
            aria_label: "Copy link to #{id}",
            title: if is_copied { t("ui-copied") } else { t("ui-copy") },
            class: if is_copied {
                "inline-flex size-7 shrink-0 items-center justify-center rounded-md text-link opacity-100 transition-all duration-150 hover:bg-text/[0.06]"
            } else {
                "inline-flex size-7 shrink-0 items-center justify-center rounded-md text-text-faint opacity-0 transition-all duration-150 hover:bg-text/[0.06] hover:text-text group-hover/heading:opacity-100 focus-visible:opacity-100"
            },
            onclick: move |_| {
                copy_link(click_id.clone());
                toast.success(t("ui-copied").to_string(), ToastOptions::new());
                let next_epoch = epoch() + 1;
                epoch.set(next_epoch);
                copied.set(true);
                schedule_after_ms(1800, move || {
                    if epoch.try_peek().is_ok_and(|current| *current == next_epoch) {
                        let _ = copied.try_write().map(|mut state| *state = false);
                    }
                });
            },
            if is_copied {
                svg {
                    class: "size-4",
                    view_box: "0 0 24 24",
                    fill: "none",
                    stroke: "currentColor",
                    stroke_width: "2.2",
                    stroke_linecap: "round",
                    stroke_linejoin: "round",
                    path { d: "M20 6 9 17l-5-5" }
                }
            } else {
                svg {
                    class: "size-4",
                    view_box: "0 0 24 24",
                    fill: "none",
                    stroke: "currentColor",
                    stroke_width: "1.9",
                    stroke_linecap: "round",
                    stroke_linejoin: "round",
                    path { d: "M10 13a5 5 0 0 0 7.54.54l3-3a5 5 0 0 0-7.07-7.07l-1.72 1.71" }
                    path { d: "M14 11a5 5 0 0 0-7.54-.54l-3 3a5 5 0 0 0 7.07 7.07l1.71-1.71" }
                }
            }
        }
    }
}

#[component]
pub fn InstallCommand() -> Element {
    rsx! {
        div { class: "action-spring group inline-flex max-w-full items-center gap-2.5 rounded-full border border-border bg-surface/85 py-1.5 pl-4 pr-2 font-mono text-xs text-text-muted backdrop-blur-sm hover:border-border-strong hover:bg-surface sm:text-sm",
            span { class: "select-none text-text-faint", "$" }
            code { class: "overflow-x-auto whitespace-nowrap text-text", "{INSTALL_CMD}" }
            CopyButton {
                text: INSTALL_CMD.to_string(),
                toast_message: t("toast-install-copied").to_string(),
            }
        }
    }
}

#[component]
pub fn DownloadButton(#[props(default = false)] compact: bool) -> Element {
    let toast = use_toast();
    let is_mac = use_is_mac();
    let download = use_dmg_download();
    let class = if compact {
        "vmux-primary-action action-spring group inline-flex h-8 items-center gap-1.5 rounded-full px-3.5 text-xs font-medium hover:-translate-y-0.5 active:translate-y-0 active:scale-[0.96] sm:text-sm"
    } else {
        "vmux-primary-action action-spring group inline-flex items-center gap-2 rounded-full px-5 py-2.5 text-sm font-medium hover:-translate-y-0.5 active:translate-y-0 active:scale-[0.97]"
    };
    let label = if compact {
        t("nav-download")
    } else {
        t("nav-download-macos")
    };

    rsx! {
        button {
            r#type: "button",
            class: "{class}",
            onclick: move |_| {
                if is_mac {
                    download(());
                } else {
                    toast.info(
                        t("toast-macos-download-title").to_string(),
                        ToastOptions::new().description(t("toast-macos-download-desc")),
                    );
                }
            },
            svg {
                class: "h-3.5 w-3.5 transition-transform duration-200 group-hover:translate-y-0.5",
                view_box: "0 0 24 24",
                fill: "none",
                stroke: "currentColor",
                stroke_width: "2.2",
                stroke_linecap: "round",
                stroke_linejoin: "round",
                path { d: "M12 3v12" }
                path { d: "m7 10 5 5 5-5" }
                path { d: "M5 21h14" }
            }
            "{label}"
        }
    }
}

#[component]
pub fn LanguagePicker(#[props(default = false)] compact: bool) -> Element {
    let locale = i18n::use_locale();
    let route = use_route::<Route>();
    let navigator = use_navigator();
    let root_id = if compact {
        "lang-picker-nav"
    } else {
        "lang-picker-footer"
    };
    let popup = crate::hooks::use_popup(root_id);
    let current = locale();
    let popover_pos = if compact {
        "right-0 top-10"
    } else {
        "left-0 bottom-10"
    };

    rsx! {
        div {
            id: "{root_id}",
            class: "relative inline-flex items-center",
            onkeydown: move |event| {
                if event.key() == Key::Escape {
                    popup.close();
                }
            },
            button {
                r#type: "button",
                aria_label: "{t(\"nav-language\")}",
                aria_expanded: if popup.is_open() { "true" } else { "false" },
                title: "{current.native_name()}",
                class: if compact {
                    "action-spring inline-flex h-8 w-8 cursor-pointer items-center justify-center rounded-full text-text-muted hover:bg-text/[0.08] hover:text-text focus:outline-none focus-visible:ring-1 focus-visible:ring-text/40 active:scale-[0.95]"
                } else {
                    "action-spring inline-flex cursor-pointer items-center gap-1.5 rounded-full border border-border bg-surface/70 px-3 py-1 text-xs text-text-muted hover:border-border-strong hover:text-text focus:outline-none focus-visible:ring-1 focus-visible:ring-text/40 active:scale-[0.97]"
                },
                onclick: move |_| popup.toggle(),
                svg {
                    class: if compact { "h-4 w-4" } else { "h-3.5 w-3.5" },
                    view_box: "0 0 24 24",
                    fill: "none",
                    stroke: "currentColor",
                    stroke_width: "1.8",
                    stroke_linecap: "round",
                    stroke_linejoin: "round",
                    "aria-hidden": "true",
                    circle { cx: "12", cy: "12", r: "10" }
                    path { d: "M2 12h20" }
                    path { d: "M12 2a15.3 15.3 0 0 1 4 10 15.3 15.3 0 0 1-4 10 15.3 15.3 0 0 1-4-10 15.3 15.3 0 0 1 4-10z" }
                }
                if !compact {
                    span { "{current.native_name()}" }
                }
            }

            if popup.is_open() {
                div { class: "animate-panel-reveal absolute {popover_pos} z-50 w-52 rounded-xl border border-border-strong bg-surface/95 p-2 shadow-2xl backdrop-blur-xl",
                    p { class: "px-2 pb-1 pt-0.5 font-mono text-[10px] uppercase tracking-[0.14em] text-text-faint",
                        "{t(\"nav-language\")}"
                    }
                    div { class: "scrollbar-hidden max-h-72 space-y-0.5 overflow-y-auto",
                        for item in Locale::ALL {
                            {
                                let next = *item;
                                let target_route = route.for_locale(next);
                                let base = route.base_path();
                                rsx! {
                                    button {
                                        r#type: "button",
                                        aria_pressed: if next == current { "true" } else { "false" },
                                        class: if next == current {
                                            "flex w-full cursor-pointer items-center justify-between gap-2 rounded-lg border border-border-strong bg-bg/80 px-2.5 py-1.5 text-left text-xs font-medium text-text"
                                        } else {
                                            "flex w-full cursor-pointer items-center justify-between gap-2 rounded-lg border border-transparent px-2.5 py-1.5 text-left text-xs text-text-muted hover:bg-bg/50 hover:text-text"
                                        },
                                        onclick: move |_| {
                                            i18n::set_locale(locale, next);
                                            let hash = i18n::current_url_hash();
                                            if hash.is_empty() {
                                                navigator.push(target_route.clone());
                                            } else {
                                                let dest = format!("{}{}", next.localized_path(base), hash);
                                                navigator.push(dest);
                                            }
                                            popup.close();
                                        },
                                        span { class: "truncate", "{next.native_name()}" }
                                        if next == current {
                                            span { class: "shrink-0 text-[11px] text-text", "✓" }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub fn SiteFooter() -> Element {
    let current = i18n::current_locale();
    let link_cls =
        "text-sm text-text-muted no-underline transition-colors duration-200 hover:text-text";
    let heading_cls = "font-mono text-[11px] uppercase tracking-[0.14em] text-text-faint";

    rsx! {
        footer { class: "border-t border-border bg-bg",
            div { class: "mx-auto max-w-6xl px-6 py-14 sm:py-16",
                div { class: "grid gap-10 sm:grid-cols-2 lg:grid-cols-5",
                    div { class: "sm:col-span-2",
                        Link {
                            class: "group inline-flex items-center gap-2 font-semibold tracking-tight text-text no-underline",
                            to: Route::home(current),
                            BrandMark {}
                            "Vmux"
                        }
                        p { class: "mt-3 max-w-xs text-sm leading-relaxed text-text-muted",
                            "{t(\"footer-tagline\")}"
                        }
                        div { class: "mt-5 flex flex-wrap items-center gap-3",
                            DownloadButton { compact: true }
                            a {
                                class: "action-spring inline-flex items-center gap-1.5 rounded-full border border-border-strong bg-surface/60 px-3.5 py-1.5 text-xs font-medium text-text no-underline hover:border-text-muted hover:bg-surface active:scale-[0.97] sm:text-sm",
                                href: GITHUB_URL,
                                target: "_blank",
                                rel: "noopener noreferrer",
                                "{t(\"nav-github\")}"
                                span { class: "text-text-faint", "↗" }
                            }
                            LanguagePicker {}
                        }
                    }

                    div {
                        p { class: "{heading_cls}", "{t(\"footer-product\")}" }
                        ul { class: "mt-4 space-y-2.5",
                            li { Link { class: "{link_cls}", to: Route::home(current), "{t(\"footer-overview\")}" } }
                            li { Link { class: "{link_cls}", to: Route::use_cases(current), "{t(\"nav-use-cases\")}" } }
                            li { Link { class: "{link_cls}", to: Route::features(current), "{t(\"nav-features\")}" } }
                            li { a { class: "{link_cls}", href: "{i18n::localize_href(\"/features#layout\")}", "{t(\"cap-layout\")}" } }
                            li { a { class: "{link_cls}", href: "{i18n::localize_href(\"/features#browser\")}", "{t(\"cap-browser\")}" } }
                            li { a { class: "{link_cls}", href: "{i18n::localize_href(\"/features#agents\")}", "{t(\"cap-agents\")}" } }
                            li { a { class: "{link_cls}", href: "{i18n::localize_href(\"/features#remote\")}", "{t(\"cap-remote\")}" } }
                        }
                    }

                    div {
                        p { class: "{heading_cls}", "{t(\"footer-developers\")}" }
                        ul { class: "mt-4 space-y-2.5",
                            li { Link { class: "{link_cls}", to: Route::framework(current), "{t(\"nav-framework\")}" } }
                            li { a { class: "{link_cls}", href: "{i18n::localize_href(\"/framework#quickstart\")}", "{t(\"dx-quickstart\")}" } }
                            li { a { class: "{link_cls}", href: "{i18n::localize_href(\"/features#code-editor\")}", "{t(\"feat-code-editor-title\")}" } }
                            li { a { class: "{link_cls}", href: "{i18n::localize_href(\"/features#git\")}", "{t(\"feat-git-title\")}" } }
                            li { a { class: "{link_cls}", href: "{i18n::localize_href(\"/features#linux-vm\")}", "{t(\"feat-linux-vm-title\")}" } }
                            li { a { class: "{link_cls}", href: "{i18n::localize_href(\"/framework#extend-vmux\")}", "{t(\"fw-nav-extend\")}" } }
                            li {
                                a {
                                    class: "{link_cls}",
                                    href: ARCHITECTURE_URL,
                                    target: "_blank",
                                    rel: "noopener noreferrer",
                                    "{t(\"footer-architecture\")} ↗"
                                }
                            }
                        }
                    }

                    div {
                        p { class: "{heading_cls}", "{t(\"footer-resources\")}" }
                        ul { class: "mt-4 space-y-2.5",
                            li {
                                a {
                                    class: "{link_cls}",
                                    href: GITHUB_URL,
                                    target: "_blank",
                                    rel: "noopener noreferrer",
                                    "{t(\"nav-github\")}"
                                }
                            }
                            li {
                                a {
                                    class: "{link_cls}",
                                    href: FRAMEWORK_DOCS_URL,
                                    target: "_blank",
                                    rel: "noopener noreferrer",
                                    "{t(\"footer-sdk-reference\")} ↗"
                                }
                            }
                            li {
                                a {
                                    class: "{link_cls}",
                                    href: "https://github.com/vmux-ai/vmux/releases",
                                    target: "_blank",
                                    rel: "noopener noreferrer",
                                    "{t(\"footer-releases\")}"
                                }
                            }
                            li {
                                a {
                                    class: "{link_cls}",
                                    href: "https://github.com/vmux-ai/vmux/issues",
                                    target: "_blank",
                                    rel: "noopener noreferrer",
                                    "{t(\"footer-issues\")}"
                                }
                            }
                            li { a { class: "{link_cls}", href: "{i18n::localize_href(\"/framework#licensing\")}", "SDK: MIT / Apache-2.0" } }
                            li {
                                a {
                                    class: "{link_cls}",
                                    href: LICENSE_URL,
                                    target: "_blank",
                                    rel: "noopener noreferrer",
                                    "App: GPL-3.0"
                                }
                            }
                        }
                    }
                }

                div { class: "mt-12 flex flex-col gap-3 border-t border-border pt-6 text-xs text-text-faint sm:flex-row sm:items-center sm:justify-between",
                    p { "{t(\"footer-built-with\")}" }
                    div { class: "flex flex-wrap items-center gap-4",
                        Link {
                            class: "text-text-faint no-underline transition-colors duration-200 hover:text-text",
                            to: Route::privacy(current),
                            "{t(\"footer-privacy\")}"
                        }
                        Link {
                            class: "text-text-faint no-underline transition-colors duration-200 hover:text-text",
                            to: Route::support(current),
                            "{t(\"footer-support\")}"
                        }
                        a {
                            class: "text-text-faint no-underline transition-colors duration-200 hover:text-text",
                            href: "{i18n::localize_href(\"/framework#licensing\")}",
                            "SDK: MIT / Apache-2.0"
                        }
                        a {
                            class: "text-text-faint no-underline transition-colors duration-200 hover:text-text",
                            href: LICENSE_URL,
                            target: "_blank",
                            rel: "noopener noreferrer",
                            "App: GPL-3.0"
                        }
                    }
                }
            }
        }
    }
}
