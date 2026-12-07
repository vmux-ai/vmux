use dioxus::prelude::*;

use crate::demos;
use crate::hooks::use_section_spy;
use crate::i18n::{t, t_or};
use crate::icons::DocIcon;
use crate::markdown;
use crate::site::{
    CopyButton, SIDEBAR_LINK_ACTIVE, SIDEBAR_LINK_IDLE, SiteFooter, SiteNav, TryInVmuxButton,
    run_prompt_deep_link,
};
use crate::video_player::ChapterVideoPlayer;

mod sections;
mod snippets;

use self::sections::{
    ArchitectureSection, EcsSection, ExamplesSection, ExtendVmuxSection, LicensingSection,
    StateAndEventsSection, TestingSection,
};
use self::snippets::{CLI_QUICKSTART, DESKTOP_APP_CODE};

struct FrameworkSection {
    slug: &'static str,
    icon_slug: &'static str,
    title: &'static str,
}

const NAV_SECTIONS: &[FrameworkSection] = &[
    FrameworkSection {
        slug: "architecture",
        icon_slug: "architecture",
        title: "Architecture",
    },
    FrameworkSection {
        slug: "quickstart",
        icon_slug: "framework-quickstart",
        title: "Quickstart",
    },
    FrameworkSection {
        slug: "ecs-architecture",
        icon_slug: "framework-core-concepts",
        title: "Pure-Data ECS",
    },
    FrameworkSection {
        slug: "state-and-events",
        icon_slug: "framework-windows-and-pages",
        title: "UiState & UiEvent",
    },
    FrameworkSection {
        slug: "extend-vmux",
        icon_slug: "feature-development",
        title: "Extend Vmux",
    },
    FrameworkSection {
        slug: "examples",
        icon_slug: "framework-examples",
        title: "Five Targets",
    },
    FrameworkSection {
        slug: "testing",
        icon_slug: "framework-testing-and-plugins",
        title: "Testing & Debug",
    },
    FrameworkSection {
        slug: "licensing",
        icon_slug: "knowledge",
        title: "Crate Map & License",
    },
];

#[component]
pub fn Framework() -> Element {
    let mut active_slug = use_signal(|| NAV_SECTIONS[0].slug.to_string());
    use_section_spy("[data-framework]", active_slug);
    let current_slug = active_slug();

    rsx! {
        div { id: "top", class: "min-h-screen bg-bg text-text",
            SiteNav {}
            main {
                section { class: "border-b border-border",
                    div { class: "mx-auto max-w-6xl px-6 pb-12 pt-14 sm:pb-14 sm:pt-18",
                        p { class: "font-mono text-xs uppercase tracking-[0.14em] text-text-faint",
                            "{t(\"fw-kicker\")}"
                        }
                        h1 { class: "mt-4 max-w-4xl font-display text-4xl font-semibold tracking-[-0.03em] text-text sm:text-5xl",
                            "{t(\"fw-title\")}"
                        }
                        p { class: "mt-4 max-w-2xl text-base leading-relaxed text-text-muted",
                            "{t(\"fw-subtitle\")}"
                        }
                        div { class: "mt-7 flex flex-wrap items-center gap-3",
                            a {
                                class: "vmux-primary-action action-spring inline-flex items-center gap-2 rounded-full px-5 py-2.5 text-sm font-medium no-underline hover:-translate-y-0.5 active:translate-y-0 active:scale-[0.97]",
                                href: "#quickstart",
                                "{t(\"dx-quickstart\")} →"
                            }
                            a {
                                class: "action-spring rounded-full border border-border-strong bg-surface/60 px-4 py-2.5 text-sm font-medium text-text no-underline hover:border-text-muted hover:bg-surface",
                                href: "#architecture",
                                "{t(\"fw-nav-architecture\")}"
                            }
                            a {
                                class: "action-spring rounded-full border border-border-strong bg-surface/60 px-4 py-2.5 text-sm font-medium text-text no-underline hover:border-text-muted hover:bg-surface",
                                href: "#examples",
                                "{t(\"fw-nav-examples\")}"
                            }
                        }
                    }
                }

                div { class: "mx-auto max-w-6xl px-6 lg:grid lg:grid-cols-[15rem_minmax(0,1fr)] lg:gap-12",
                    aside { class: "hidden lg:block lg:border-r lg:border-border lg:pr-6",
                        nav {
                            aria_label: "Framework sections",
                            class: "scrollbar-hidden sticky top-20 max-h-[calc(100vh-5rem)] overflow-y-auto py-10",
                            ul { class: "space-y-0.5",
                                for item in NAV_SECTIONS {
                                    li {
                                        a {
                                            class: if current_slug == item.slug {
                                                SIDEBAR_LINK_ACTIVE
                                            } else {
                                                SIDEBAR_LINK_IDLE
                                            },
                                            href: "#{item.slug}",
                                            onclick: move |_| active_slug.set(item.slug.to_string()),
                                            DocIcon { slug: item.icon_slug.to_string() }
                                            span { class: "truncate", {t_or(&format!("fw-nav-{}", item.slug), item.title)} }
                                        }
                                    }
                                }
                            }
                        }
                    }

                    div { class: "divide-y divide-border",
                        ArchitectureSection {}
                        QuickstartSection {}
                        EcsSection {}
                        StateAndEventsSection {}
                        ExtendVmuxSection {}
                        ExamplesSection {}
                        TestingSection {}
                        LicensingSection {}
                    }
                }
            }
            SiteFooter {}
        }
    }
}

#[component]
fn QuickstartSection() -> Element {
    let data = demos::catalog();
    let media_base = data.effective_media_base_url().to_string();
    let fw_entry = data.find("framework");
    rsx! {
        section { id: "quickstart", "data-framework": "quickstart", class: "scroll-mt-24 py-12 sm:py-16",
            div { class: "flex flex-wrap items-start justify-between gap-4",
                div { class: "min-w-0 flex-1",
                    h2 { class: "text-2xl font-semibold tracking-[-0.02em] text-text sm:text-3xl",
                        "{t(\"fw-qs-title\")}"
                    }
                    p { class: "mt-2 max-w-2xl text-sm leading-relaxed text-text-muted sm:text-base",
                        "{t(\"fw-qs-body\")}"
                    }
                }
                TryInVmuxButton { url: run_prompt_deep_link("Scaffold a new Vmux SDK app with `vmux new my_app --template desktop` and start `vmux serve`") }
            }
            if let Some(entry) = fw_entry {
                div { class: "mt-6",
                    ChapterVideoPlayer {
                        entry,
                        media_base_url: media_base,
                        always_mounted: false,
                        side_chapters: true,
                    }
                }
            }
            div { class: "mt-6 grid gap-5",
                CodeBlock {
                    label: "Terminal".to_string(),
                    lang: "bash".to_string(),
                    code: CLI_QUICKSTART.to_string(),
                    toast: t("toast-command-copied").to_string(),
                    try_url: Some(run_prompt_deep_link(
                        "Scaffold a new Vmux SDK app with `vmux new my_app --template desktop` and run `vmux serve`",
                    )),
                }
                CodeBlock {
                    label: "src/main.rs".to_string(),
                    lang: "rust".to_string(),
                    code: DESKTOP_APP_CODE.to_string(),
                    toast: t("toast-code-copied").to_string(),
                    try_url: Some(run_prompt_deep_link(
                        "Run `vmux example desktop_counter` to launch this minimal Vmux SDK desktop app",
                    )),
                }
            }
        }
    }
}

#[component]
pub(super) fn TutorialFigure(src: String, alt: &'static str, caption: &'static str) -> Element {
    rsx! {
        figure { class: "mt-5",
            div { class: "media-stage media-stage-framework",
                div { class: "media-window",
                    img {
                        src: "{src}",
                        alt: "{alt}",
                        loading: "lazy",
                        class: "block h-auto w-full",
                    }
                }
            }
            figcaption { class: "mt-2.5 text-xs text-text-muted",
                "{caption}"
            }
        }
    }
}

#[component]
pub(super) fn TargetIcon(target: &'static str) -> Element {
    rsx! {
        span {
            title: "{target}",
            aria_label: "{target}",
            class: "inline-flex h-6 w-6 shrink-0 items-center justify-center rounded-md text-text-faint",
            match target {
                "Desktop" => rsx! {
                    svg {
                        class: "h-3.5 w-3.5",
                        view_box: "0 0 24 24",
                        fill: "none",
                        stroke: "currentColor",
                        stroke_width: "1.8",
                        stroke_linecap: "round",
                        stroke_linejoin: "round",
                        "aria-hidden": "true",
                        rect { x: "2", y: "3", width: "20", height: "14", rx: "2" }
                        path { d: "M8 21h8" }
                        path { d: "M12 17v4" }
                    }
                },
                "Web" => rsx! {
                    svg {
                        class: "h-3.5 w-3.5",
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
                },
                "TUI" => rsx! {
                    svg {
                        class: "h-3.5 w-3.5",
                        view_box: "0 0 24 24",
                        fill: "none",
                        stroke: "currentColor",
                        stroke_width: "1.8",
                        stroke_linecap: "round",
                        stroke_linejoin: "round",
                        "aria-hidden": "true",
                        polyline { points: "4 17 10 11 4 5" }
                        line { x1: "12", y1: "19", x2: "20", y2: "19" }
                    }
                },
                "Mobile" => rsx! {
                    svg {
                        class: "h-3.5 w-3.5",
                        view_box: "0 0 24 24",
                        fill: "none",
                        stroke: "currentColor",
                        stroke_width: "1.8",
                        stroke_linecap: "round",
                        stroke_linejoin: "round",
                        "aria-hidden": "true",
                        rect { x: "5", y: "2", width: "14", height: "20", rx: "2" }
                        path { d: "M12 18h.01" }
                    }
                },
                _ => rsx! {
                    svg {
                        class: "h-3.5 w-3.5",
                        view_box: "0 0 24 24",
                        fill: "none",
                        stroke: "currentColor",
                        stroke_width: "1.8",
                        stroke_linecap: "round",
                        stroke_linejoin: "round",
                        "aria-hidden": "true",
                        rect { x: "2", y: "2", width: "20", height: "8", rx: "2" }
                        rect { x: "2", y: "14", width: "20", height: "8", rx: "2" }
                        line { x1: "6", y1: "6", x2: "6.01", y2: "6" }
                        line { x1: "6", y1: "18", x2: "6.01", y2: "18" }
                    }
                },
            }
        }
    }
}

#[component]
pub(super) fn CodeBlock(
    label: String,
    lang: String,
    code: String,
    toast: String,
    #[props(default)] try_url: Option<String>,
) -> Element {
    let html = markdown::highlight_code(&lang, &code);
    rsx! {
        div { class: "code-surface group relative overflow-hidden rounded-xl border transition-colors duration-200",
            div { class: "flex items-center justify-between border-b border-white/10 bg-white/[0.03] px-4 py-2 font-mono text-xs text-[#9ca3af]",
                span { "{label}" }
                div { class: "flex items-center gap-2",
                    CopyButton {
                        text: code,
                        toast_message: toast,
                        dark_surface: true,
                    }
                    if let Some(url) = try_url {
                        TryInVmuxButton { url }
                    }
                }
            }
            pre { class: "overflow-x-auto p-4",
                code {
                    class: "font-mono text-xs leading-relaxed sm:text-sm",
                    dangerous_inner_html: "{html}",
                }
            }
        }
    }
}
