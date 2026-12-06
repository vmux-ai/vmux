use dioxus::prelude::*;
use dioxus_primitives::toast::{ToastOptions, use_toast};

use crate::Route;
use crate::hooks::{schedule_after_ms, use_clipboard_copy, use_dmg_download, use_is_mac};
use crate::i18n::{self, Locale, t};

pub const GITHUB_URL: &str = "https://github.com/vmux-ai/vmux";
pub const LICENSE_URL: &str = "https://github.com/vmux-ai/vmux/blob/main/LICENSE";
pub const ARCHITECTURE_URL: &str =
    "https://github.com/vmux-ai/vmux/blob/main/docs/dx/architecture.md";
pub const FRAMEWORK_DOCS_URL: &str = "https://github.com/vmux-ai/vmux/tree/main/docs/dx/framework";
pub const INSTALL_CMD: &str = "curl -fsSL https://vmux.ai/install | sh";
pub const SIDEBAR_LINK_ACTIVE: &str = "action-spring group flex items-center gap-2.5 rounded-lg bg-white/[0.08] px-3 py-1.5 text-sm font-medium text-text no-underline shadow-[inset_0_1px_0_rgba(255,255,255,0.06)] active:scale-[0.99]";
pub const SIDEBAR_LINK_IDLE: &str = "action-spring group flex items-center gap-2.5 rounded-lg px-3 py-1.5 text-sm text-text-muted no-underline hover:bg-white/[0.04] hover:text-text active:scale-[0.99]";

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
    let use_cases_active = matches!(route, Route::UseCasesPage {});
    let features_active = matches!(route, Route::FeaturesPage {});
    let framework_active = matches!(route, Route::FrameworkPage {} | Route::DxPage {});
    let active_pill = "action-spring rounded-full bg-white/[0.1] px-3 py-1 text-text no-underline shadow-[inset_0_1px_0_rgba(255,255,255,0.08)] active:scale-[0.97]";
    let idle_pill = "action-spring rounded-full px-3 py-1 text-text-muted no-underline hover:bg-white/[0.06] hover:text-text active:scale-[0.97]";
    let mobile_active = "action-spring rounded-full bg-white/[0.1] px-2.5 py-1 text-xs text-text no-underline active:scale-[0.97] sm:hidden";
    let mobile_idle = "action-spring rounded-full px-2.5 py-1 text-xs text-text-muted no-underline hover:bg-white/[0.06] hover:text-text active:scale-[0.97] sm:hidden";

    rsx! {
        header { class: "pointer-events-none sticky top-0 z-40 px-4 pt-3 sm:px-6 sm:pt-4",
            nav { class: "pointer-events-auto mx-auto flex h-12 max-w-4xl items-center justify-between rounded-full border border-white/10 bg-surface/75 px-3 pl-4 text-sm shadow-[0_8px_32px_rgba(0,0,0,0.45),inset_0_1px_0_rgba(255,255,255,0.06)] backdrop-blur-xl transition-all duration-300 hover:border-white/15 sm:h-13 sm:px-4",
                div { class: "flex items-center gap-3 sm:gap-4",
                    Link {
                        class: "group action-spring flex items-center gap-2 rounded-full py-1 pr-2 font-semibold tracking-tight text-text no-underline active:scale-[0.97]",
                        to: Route::Home {},
                        BrandMark {}
                        "Vmux"
                    }
                    div { class: "hidden items-center gap-1 sm:flex",
                        Link {
                            class: if use_cases_active { active_pill } else { idle_pill },
                            to: Route::UseCasesPage {},
                            "{t(\"nav-use-cases\")}"
                        }
                        Link {
                            class: if features_active { active_pill } else { idle_pill },
                            to: Route::FeaturesPage {},
                            "{t(\"nav-features\")}"
                        }
                        Link {
                            class: if framework_active { active_pill } else { idle_pill },
                            to: Route::FrameworkPage {},
                            "{t(\"nav-framework\")}"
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
                    Link {
                        class: if use_cases_active { mobile_active } else { mobile_idle },
                        to: Route::UseCasesPage {},
                        "{t(\"nav-use-cases\")}"
                    }
                    Link {
                        class: if features_active { mobile_active } else { mobile_idle },
                        to: Route::FeaturesPage {},
                        "{t(\"nav-features\")}"
                    }
                    Link {
                        class: if framework_active { mobile_active } else { mobile_idle },
                        to: Route::FrameworkPage {},
                        "{t(\"nav-framework\")}"
                    }
                    ThemeToggle {}
                    LanguagePicker { compact: true }
                    DownloadButton { compact: true }
                }
            }
        }
    }
}

#[component]
pub fn CopyButton(
    text: String,
    toast_message: String,
    #[props(default = false)] overlay: bool,
) -> Element {
    let toast = use_toast();
    let copy = use_clipboard_copy();
    let mut copied = use_signal(|| false);
    let mut epoch = use_signal(|| 0u64);
    let is_copied = copied();
    let base = if is_copied {
        "action-spring animate-pill-pop inline-flex shrink-0 items-center gap-1.5 rounded-full border border-link/60 bg-bg/90 px-2.5 py-1 font-sans text-xs font-medium text-link shadow-md backdrop-blur-md active:scale-[0.95]"
    } else if overlay {
        "action-spring inline-flex shrink-0 items-center gap-1.5 rounded-full border border-border-strong bg-bg/85 px-2.5 py-1 font-sans text-xs font-medium text-text-muted shadow-md backdrop-blur-md hover:border-text-muted hover:bg-surface-hover hover:text-text active:scale-[0.95]"
    } else {
        "action-spring inline-flex shrink-0 items-center gap-1.5 rounded-full border border-border-strong bg-surface-hover/50 px-2.5 py-0.5 font-sans text-xs font-medium text-text-muted hover:border-text-muted hover:bg-surface-hover hover:text-text active:scale-[0.95]"
    };
    let visibility = if overlay {
        if is_copied {
            "absolute right-3 top-3 z-10 opacity-100 translate-y-0 pointer-events-auto"
        } else {
            "absolute right-3 top-3 z-10 opacity-0 translate-y-0.5 pointer-events-none group-hover:opacity-100 group-hover:translate-y-0 group-hover:pointer-events-auto group-focus-within:opacity-100 group-focus-within:translate-y-0 group-focus-within:pointer-events-auto focus:opacity-100 focus:pointer-events-auto"
        }
    } else {
        ""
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
                    if *epoch.peek() == next_epoch {
                        copied.set(false);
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
pub fn InstallCommand() -> Element {
    rsx! {
        div { class: "action-spring inline-flex max-w-full items-center gap-2.5 rounded-full border border-border bg-surface/85 py-1.5 pl-4 pr-2 font-mono text-xs text-text-muted backdrop-blur-sm hover:border-border-strong hover:bg-surface sm:text-sm",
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
pub fn ThemeToggle() -> Element {
    let dark = crate::hooks::use_site_theme();
    let is_dark = dark();
    rsx! {
        button {
            r#type: "button",
            aria_label: if is_dark { "Switch to light theme" } else { "Switch to dark theme" },
            title: if is_dark { "Light theme" } else { "Dark theme" },
            class: "action-spring inline-flex h-8 w-8 cursor-pointer items-center justify-center rounded-full text-text-muted hover:bg-white/[0.08] hover:text-text focus:outline-none focus-visible:ring-1 focus-visible:ring-text/40 active:scale-[0.95]",
            onclick: move |_| crate::hooks::toggle_site_theme(dark),
            if is_dark {
                svg {
                    class: "h-4 w-4",
                    view_box: "0 0 24 24",
                    fill: "none",
                    stroke: "currentColor",
                    stroke_width: "1.8",
                    stroke_linecap: "round",
                    stroke_linejoin: "round",
                    "aria-hidden": "true",
                    circle { cx: "12", cy: "12", r: "4" }
                    path { d: "M12 2v2" }
                    path { d: "M12 20v2" }
                    path { d: "m4.93 4.93 1.41 1.41" }
                    path { d: "m17.66 17.66 1.41 1.41" }
                    path { d: "M2 12h2" }
                    path { d: "M20 12h2" }
                    path { d: "m6.34 17.66-1.41 1.41" }
                    path { d: "m19.07 4.93-1.41 1.41" }
                }
            } else {
                svg {
                    class: "h-4 w-4",
                    view_box: "0 0 24 24",
                    fill: "none",
                    stroke: "currentColor",
                    stroke_width: "1.8",
                    stroke_linecap: "round",
                    stroke_linejoin: "round",
                    "aria-hidden": "true",
                    path { d: "M12 3a6 6 0 0 0 9 9 9 9 0 1 1-9-9Z" }
                }
            }
        }
    }
}

#[component]
pub fn LanguagePicker(#[props(default = false)] compact: bool) -> Element {
    let locale = i18n::use_locale();
    let current = locale();

    if compact {
        return rsx! {
            label {
                title: "{current.native_name()}",
                class: "action-spring relative inline-flex h-8 w-8 cursor-pointer items-center justify-center rounded-full text-text-muted hover:bg-white/[0.08] hover:text-text focus-within:ring-1 focus-within:ring-text/40 active:scale-[0.95]",
                span { class: "sr-only", "{t(\"nav-language\")}" }
                svg {
                    class: "pointer-events-none h-4 w-4",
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
                select {
                    aria_label: "{t(\"nav-language\")}",
                    class: "absolute inset-0 h-full w-full cursor-pointer opacity-0",
                    value: "{current.code()}",
                    onchange: move |event| {
                        if let Some(next) = Locale::from_tag(&event.value()) {
                            i18n::set_locale(locale, next);
                        }
                    },
                    for item in Locale::ALL {
                        option {
                            value: "{item.code()}",
                            selected: *item == current,
                            "{item.native_name()}"
                        }
                    }
                }
            }
        };
    }

    rsx! {
        label { class: "relative inline-flex items-center",
            span { class: "sr-only", "{t(\"nav-language\")}" }
            svg {
                class: "pointer-events-none absolute left-2.5 h-3.5 w-3.5 text-text-muted",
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
            select {
                aria_label: "{t(\"nav-language\")}",
                class: "cursor-pointer appearance-none rounded-full border border-border bg-surface/70 py-1 pl-7 pr-6 text-xs text-text-muted transition-colors hover:border-border-strong hover:text-text focus:border-link focus:outline-none",
                value: "{current.code()}",
                onchange: move |event| {
                    if let Some(next) = Locale::from_tag(&event.value()) {
                        i18n::set_locale(locale, next);
                    }
                },
                for item in Locale::ALL {
                    option {
                        value: "{item.code()}",
                        selected: *item == current,
                        "{item.native_name()}"
                    }
                }
            }
        }
    }
}

#[component]
pub fn SiteFooter() -> Element {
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
                            to: Route::Home {},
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
                            li { Link { class: "{link_cls}", to: Route::Home {}, "{t(\"footer-overview\")}" } }
                            li { Link { class: "{link_cls}", to: Route::UseCasesPage {}, "{t(\"nav-use-cases\")}" } }
                            li { Link { class: "{link_cls}", to: Route::FeaturesPage {}, "{t(\"nav-features\")}" } }
                            li { a { class: "{link_cls}", href: "/features#layout", "{t(\"cap-layout\")}" } }
                            li { a { class: "{link_cls}", href: "/features#browser", "{t(\"cap-browser\")}" } }
                            li { a { class: "{link_cls}", href: "/features#agents", "{t(\"cap-agents\")}" } }
                            li { a { class: "{link_cls}", href: "/features#remote", "{t(\"cap-remote\")}" } }
                        }
                    }

                    div {
                        p { class: "{heading_cls}", "{t(\"footer-developers\")}" }
                        ul { class: "mt-4 space-y-2.5",
                            li { Link { class: "{link_cls}", to: Route::FrameworkPage {}, "{t(\"nav-framework\")}" } }
                            li { a { class: "{link_cls}", href: "/framework#quickstart", "{t(\"dx-quickstart\")}" } }
                            li { a { class: "{link_cls}", href: "/features#code-and-git", "{t(\"cap-code-and-git\")}" } }
                            li { a { class: "{link_cls}", href: "/features#terminal-vm", "{t(\"cap-terminal-vm\")}" } }
                            li { a { class: "{link_cls}", href: "/framework#extend-vmux", "{t(\"fw-nav-extend\")}" } }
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
                            li { a { class: "{link_cls}", href: "/framework#licensing", "SDK: MIT / Apache-2.0" } }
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
                            to: Route::PrivacyPage {},
                            "{t(\"footer-privacy\")}"
                        }
                        Link {
                            class: "text-text-faint no-underline transition-colors duration-200 hover:text-text",
                            to: Route::SupportPage {},
                            "{t(\"footer-support\")}"
                        }
                        a {
                            class: "text-text-faint no-underline transition-colors duration-200 hover:text-text",
                            href: "/framework#licensing",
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
