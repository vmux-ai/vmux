use dioxus::prelude::*;
use dioxus_primitives::toast::{ToastOptions, use_toast};

use crate::Route;
use crate::hooks::{use_clipboard_copy, use_dmg_download, use_is_mac};

pub const GITHUB_URL: &str = "https://github.com/vmux-ai/vmux";
pub const LICENSE_URL: &str = "https://github.com/vmux-ai/vmux/blob/main/LICENSE";
pub const INSTALL_CMD: &str = "curl -fsSL https://vmux.ai/install | sh";

const ICON: Asset = asset!("/assets/icon.png");

#[component]
pub fn SiteNav() -> Element {
    let route = use_route::<Route>();
    let framework_active = matches!(route, Route::FrameworkPage {});
    let docs_active = matches!(route, Route::DocsIndex {} | Route::DocPage { .. });

    rsx! {
        header { class: "sticky top-0 z-40 border-b border-border bg-bg/95 backdrop-blur-sm",
            nav { class: "mx-auto flex h-14 max-w-6xl items-center justify-between px-6 text-sm",
                div { class: "flex items-center gap-6",
                    Link {
                        class: "flex items-center gap-2 font-semibold tracking-tight text-text no-underline",
                        to: Route::Home {},
                        img { src: ICON, alt: "Vmux", class: "h-5 w-5 rounded" }
                        "Vmux"
                    }
                    div { class: "hidden items-center gap-5 sm:flex",
                        Link {
                            class: if docs_active { "text-text no-underline" } else { "text-text-muted no-underline transition-colors hover:text-text" },
                            to: Route::DocsIndex {},
                            "Docs"
                        }
                        Link {
                            class: if framework_active { "text-text no-underline" } else { "text-text-muted no-underline transition-colors hover:text-text" },
                            to: Route::FrameworkPage {},
                            "Framework"
                        }
                        a {
                            class: "text-text-muted no-underline transition-colors hover:text-text",
                            href: GITHUB_URL,
                            target: "_blank",
                            rel: "noopener noreferrer",
                            "GitHub"
                        }
                    }
                }
                div { class: "flex items-center gap-3",
                    Link {
                        class: "text-text-muted no-underline hover:text-text sm:hidden",
                        to: Route::DocsIndex {},
                        "Docs"
                    }
                    Link {
                        class: "text-text-muted no-underline hover:text-text sm:hidden",
                        to: Route::FrameworkPage {},
                        "Framework"
                    }
                    DownloadButton { compact: true }
                }
            }
        }
    }
}

#[component]
pub fn InstallCommand() -> Element {
    let toast = use_toast();
    let copy = use_clipboard_copy();

    rsx! {
        div { class: "inline-flex max-w-full items-center gap-2 rounded-md border border-border bg-surface px-3 py-2 font-mono text-xs text-text-muted sm:text-sm",
            span { class: "select-none text-text-faint", "$" }
            code { class: "overflow-x-auto whitespace-nowrap text-text", "{INSTALL_CMD}" }
            button {
                r#type: "button",
                class: "shrink-0 rounded border border-border-strong px-2 py-0.5 font-sans text-xs font-medium text-text-muted transition-colors hover:border-text-muted hover:text-text",
                onclick: move |_| {
                    copy(INSTALL_CMD.to_string());
                    toast.success("Install command copied".to_string(), ToastOptions::new());
                },
                "Copy"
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
        "rounded-md bg-accent px-3.5 py-1.5 text-sm font-medium text-bg transition-colors hover:bg-accent-hover"
    } else {
        "rounded-md bg-accent px-5 py-2.5 text-sm font-medium text-bg transition-colors hover:bg-accent-hover"
    };
    let label = if compact {
        "Download"
    } else {
        "Download for macOS"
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
                        "macOS download".to_string(),
                        ToastOptions::new()
                            .description("Prebuilt installers target macOS 13+ (Apple Silicon)."),
                    );
                }
            },
            "{label}"
        }
    }
}

#[component]
pub fn SiteFooter() -> Element {
    rsx! {
        footer { class: "border-t border-border",
            div { class: "mx-auto flex max-w-6xl flex-col gap-4 px-6 py-8 text-xs text-text-faint sm:flex-row sm:items-center sm:justify-between",
                div { class: "flex flex-wrap items-center gap-4",
                    span { class: "font-medium text-text-muted", "Vmux" }
                    Link { class: "text-text-faint no-underline hover:text-text", to: Route::DocsIndex {}, "Docs" }
                    Link { class: "text-text-faint no-underline hover:text-text", to: Route::FrameworkPage {}, "Framework" }
                    a {
                        class: "text-text-faint no-underline hover:text-text",
                        href: GITHUB_URL,
                        target: "_blank",
                        rel: "noopener noreferrer",
                        "GitHub"
                    }
                }
                div { class: "flex flex-wrap items-center gap-4",
                    Link {
                        class: "text-text-faint no-underline hover:text-text",
                        to: Route::DocPage { slug: "framework-reference".into() },
                        "SDK: MIT / Apache-2.0"
                    }
                    a {
                        class: "text-text-faint no-underline hover:text-text",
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
