use dioxus::prelude::*;

use crate::Route;
use crate::demos;
use crate::feature_catalog::{FeatureGroup, FeatureItem, FeatureStage, all_features};
use crate::hooks::{seek_video, use_section_spy, use_video_chapters};
use crate::i18n::{t, t_or};
use crate::icons::DocIcon;
use crate::site::{
    CopyButton, DownloadButton, SIDEBAR_LINK_ACTIVE, SIDEBAR_LINK_IDLE, SiteFooter, SiteNav,
};

#[component]
pub fn Features() -> Element {
    let features = all_features();
    let mut filter = use_signal(|| Option::<FeatureGroup>::None);
    let mut active_slug = use_signal(|| features[0].slug.to_string());
    use_section_spy("[data-feature]", active_slug);
    let selected = filter();
    let current_slug = active_slug();
    let visible: Vec<&'static FeatureItem> = features
        .iter()
        .copied()
        .filter(|item| selected.is_none_or(|group| item.group == group))
        .collect();

    rsx! {
        div { id: "top", class: "min-h-screen bg-bg text-text",
            SiteNav {}
            main {
                section { class: "border-b border-border",
                    div { class: "mx-auto max-w-6xl px-6 pb-12 pt-14 sm:pb-14 sm:pt-18",
                        p { class: "font-mono text-xs uppercase tracking-[0.14em] text-text-faint",
                            "{t(\"features-kicker\")}"
                        }
                        h1 { class: "mt-4 max-w-4xl font-display text-4xl font-semibold tracking-[-0.03em] text-text sm:text-5xl",
                            "{t(\"features-title\")}"
                        }
                        p { class: "mt-4 max-w-2xl text-base leading-relaxed text-text-muted",
                            "{t(\"features-subtitle\")}"
                        }
                        div { class: "mt-7 flex flex-wrap items-center gap-2",
                            button {
                                r#type: "button",
                                class: if selected.is_none() {
                                    "cursor-pointer rounded-full border border-border-strong bg-text/[0.08] px-3.5 py-1.5 text-xs font-medium text-text focus:outline-none focus-visible:ring-1 focus-visible:ring-text/50 sm:text-sm"
                                } else {
                                    "cursor-pointer rounded-full border border-border bg-surface/60 px-3.5 py-1.5 text-xs font-medium text-text-muted hover:border-border-strong hover:text-text focus:outline-none focus-visible:ring-1 focus-visible:ring-text/50 sm:text-sm"
                                },
                                onclick: move |_| filter.set(None),
                                "{t(\"uc-all\")} ({features.len()})"
                            }
                            for group in FeatureGroup::ALL {
                                button {
                                    r#type: "button",
                                    class: if selected == Some(*group) {
                                        "cursor-pointer rounded-full border border-border-strong bg-text/[0.08] px-3.5 py-1.5 text-xs font-medium text-text focus:outline-none focus-visible:ring-1 focus-visible:ring-text/50 sm:text-sm"
                                    } else {
                                        "cursor-pointer rounded-full border border-border bg-surface/60 px-3.5 py-1.5 text-xs font-medium text-text-muted hover:border-border-strong hover:text-text focus:outline-none focus-visible:ring-1 focus-visible:ring-text/50 sm:text-sm"
                                    },
                                    onclick: move |_| filter.set(Some(*group)),
                                    "{t(group.label())}"
                                }
                            }
                        }
                    }
                }

                div { class: "mx-auto max-w-6xl px-6 lg:grid lg:grid-cols-[15rem_minmax(0,1fr)] lg:gap-12",
                    aside { class: "hidden lg:block lg:border-r lg:border-border lg:pr-6",
                        nav {
                            aria_label: "Feature categories",
                            class: "scrollbar-hidden sticky top-20 max-h-[calc(100vh-5rem)] overflow-y-auto py-10",
                            for group in FeatureGroup::ALL {
                                div { class: "mb-6 last:mb-0",
                                    button {
                                        r#type: "button",
                                        class: if selected == Some(*group) {
                                            "mb-2 flex w-full cursor-pointer items-center justify-between px-3 text-left font-mono text-[11px] uppercase tracking-[0.14em] text-text focus:outline-none"
                                        } else {
                                            "mb-2 flex w-full cursor-pointer items-center justify-between px-3 text-left font-mono text-[11px] uppercase tracking-[0.14em] text-text-faint hover:text-text focus:outline-none"
                                        },
                                        onclick: move |_| {
                                            if filter() == Some(*group) {
                                                filter.set(None);
                                            } else {
                                                filter.set(Some(*group));
                                            }
                                        },
                                        "{t(group.label())}"
                                    }
                                    ul { class: "space-y-0.5",
                                        for item in features.iter().copied().filter(|entry| entry.group == *group) {
                                            li {
                                                a {
                                                    class: if current_slug == item.slug {
                                                        SIDEBAR_LINK_ACTIVE
                                                    } else {
                                                        SIDEBAR_LINK_IDLE
                                                    },
                                                    href: "#{item.slug}",
                                                    onclick: move |_| {
                                                        active_slug.set(item.slug.to_string());
                                                        if filter().is_some_and(|active| active != item.group) {
                                                            filter.set(None);
                                                        }
                                                    },
                                                    DocIcon { slug: item.icon_slug.to_string() }
                                                    span { class: "truncate", {t_or(&format!("cap-{}", item.slug), item.title)} }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }

                    div { class: "divide-y divide-border",
                        for item in visible {
                            FeatureSection { item }
                        }
                    }
                }
                FeaturesClosingCta {}
            }
            SiteFooter {}
        }
    }
}

fn step_shortcut(slug: &str, idx: usize) -> &'static str {
    match (slug, idx) {
        ("layout", 0) => "Ctrl+B s",
        ("layout", 1) => "⌘T",
        ("layout", 2) => "⌘D · Ctrl+B %",
        ("layout", 3) => "⌘N · ⌘⇧J/K",
        ("command-bar", 0) => "⌘K · ⌘P",
        ("command-bar", 1) => "⌘L",
        ("command-bar", 2) => "⌘/",
        ("command-bar", 3) => "vmux://shortcuts/",
        ("themes-profiles", 0) => "⌘,",
        _ => "",
    }
}

fn feature_video_urls(demo_slug: &str, fallback_poster: &str) -> (String, String) {
    let data = demos::catalog();
    let base = data.effective_media_base_url();
    if let Some(entry) = std::iter::once(&data.hero)
        .chain(data.use_cases.iter())
        .chain(data.feature_demos.iter())
        .find(|entry| entry.slug == demo_slug)
    {
        return (entry.video_url(base), entry.poster_url(base));
    }
    ("/vmux-demo.mp4".to_string(), fallback_poster.to_string())
}

#[component]
fn FeatureSection(item: &'static FeatureItem) -> Element {
    let mut active_step = use_signal(|| 0usize);
    let mut step_progress = use_signal(|| 0.0f64);
    if let FeatureStage::ChapterVideo {
        video_id, starts, ..
    } = item.stage
    {
        use_video_chapters(video_id, starts, active_step, step_progress);
    }
    let current = active_step().min(item.steps.len().saturating_sub(1));
    let title = t_or(&format!("feat-{}-title", item.slug), item.title);
    let lead = t_or(&format!("feat-{}-lead", item.slug), item.lead);

    rsx! {
        section { id: "{item.slug}", "data-feature": "{item.slug}", class: "scroll-mt-24 py-12 sm:py-16",
            h2 { class: "text-2xl font-semibold tracking-[-0.02em] text-text sm:text-3xl",
                "{title}"
            }
            p { class: "mt-2 max-w-2xl text-sm leading-relaxed text-text-muted sm:text-base",
                "{lead}"
            }

            if let Some(cmd) = item.command {
                div { class: "group mt-5 flex items-center justify-between gap-3 rounded-xl border border-border-strong bg-code-bg px-4 py-2.5",
                    code { class: "min-w-0 truncate font-mono text-xs text-text sm:text-sm",
                        "{cmd}"
                    }
                    CopyButton {
                        text: cmd.to_string(),
                        toast_message: t("toast-command-copied").to_string(),
                    }
                }
            }

            div { class: "mt-6 grid gap-6 lg:grid-cols-[minmax(0,1fr)_18.5rem] lg:items-start",
                div { class: "media-stage",
                    div { class: "media-window",
                    match item.stage {
                        FeatureStage::ChapterVideo { video_id, demo_slug, poster, alt, .. } => {
                            let (src, resolved_poster) = feature_video_urls(demo_slug, poster);
                            rsx! {
                                video {
                                    id: "{video_id}",
                                    class: "block h-auto w-full",
                                    src: "{src}",
                                    poster: "{resolved_poster}",
                                    autoplay: true,
                                    muted: true,
                                    r#loop: true,
                                    playsinline: true,
                                    preload: "metadata",
                                    aria_label: "{alt}",
                                }
                            }
                        }
                        FeatureStage::StepScreenshots(frames) => {
                            let (src, alt) = frames
                                .get(current)
                                .or_else(|| frames.first())
                                .copied()
                                .unwrap_or(("/screenshots/workspace-overview.png", "Vmux workspace"));
                            rsx! {
                                img {
                                    key: "{src}",
                                    src: "{src}",
                                    alt: "{alt}",
                                    loading: "lazy",
                                    class: "block h-auto w-full",
                                }
                            }
                        }
                    }
                    }
                }

                ol { class: "m-0 flex list-none flex-col border-l border-border",
                    for (idx, (head, detail)) in item.steps.iter().enumerate() {
                        li {
                            button {
                                r#type: "button",
                                aria_pressed: if idx == current { "true" } else { "false" },
                                class: if idx == current {
                                    "-ml-px flex w-full cursor-pointer items-baseline gap-3 border-l-2 border-text py-2.5 pl-4 pr-2 text-left transition-colors duration-150 focus:outline-none focus-visible:ring-1 focus-visible:ring-text/40"
                                } else {
                                    "-ml-px flex w-full cursor-pointer items-baseline gap-3 border-l-2 border-transparent py-2 pl-4 pr-2 text-left transition-colors duration-150 hover:border-border-strong focus:outline-none focus-visible:ring-1 focus-visible:ring-text/40"
                                },
                                onclick: move |_| {
                                    active_step.set(idx);
                                    if let FeatureStage::ChapterVideo {
                                        video_id, starts, ..
                                    } = item.stage
                                    {
                                        step_progress.set(0.0);
                                        let sec = starts.get(idx).copied().unwrap_or(0.0);
                                        seek_video(video_id, sec);
                                    }
                                },
                                span { class: if idx == current { "shrink-0 font-mono text-[11px] text-text" } else { "shrink-0 font-mono text-[11px] text-text-faint" },
                                    "0{idx + 1}"
                                }
                                div { class: "min-w-0 flex-1",
                                    div { class: "flex flex-wrap items-baseline justify-between gap-2",
                                        p { class: if idx == current { "text-sm font-medium text-text" } else { "text-sm font-medium text-text-muted" },
                                            {t_or(&format!("feat-{}-s{}-head", item.slug, idx + 1), head)}
                                        }
                                        if !step_shortcut(item.slug, idx).is_empty() {
                                            kbd { class: "shrink-0 rounded border border-border bg-code-bg px-1.5 py-0.5 font-mono text-[10px] text-text-faint",
                                                "{step_shortcut(item.slug, idx)}"
                                            }
                                        }
                                    }
                                    if idx == current {
                                        p { class: "mt-1 text-xs leading-relaxed text-text-muted",
                                            {t_or(&format!("feat-{}-s{}-detail", item.slug, idx + 1), detail)}
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            div { class: "mt-3 flex flex-wrap gap-x-4 gap-y-1.5 text-xs",
                for (label, icon, href) in item.links {
                    a {
                        class: "action-spring group inline-flex items-center gap-1.5 text-text-muted no-underline transition-colors hover:text-text active:scale-[0.98]",
                        href: "{href}",
                        span { class: "text-text-faint transition-colors group-hover:text-text-muted",
                            DocIcon { slug: (*icon).to_string() }
                        }
                        {t_or(&format!("demo-{icon}-title"), &t_or(&format!("cap-{icon}"), label))}
                        span { class: "inline-block text-text-faint transition-transform duration-200 group-hover:translate-x-0.5 group-hover:text-text-muted", "→" }
                    }
                }
            }
        }
    }
}

#[component]
fn FeaturesClosingCta() -> Element {
    rsx! {
        section { class: "border-t border-border",
            div { class: "mx-auto flex max-w-6xl flex-col gap-6 px-6 py-16 sm:flex-row sm:items-center sm:justify-between sm:py-20",
                div { class: "max-w-xl",
                    p { class: "font-mono text-[11px] uppercase tracking-[0.14em] text-text-faint",
                        "{t(\"uc-closing-kicker\")}"
                    }
                    h2 { class: "mt-2 text-2xl font-semibold tracking-tight text-text sm:text-3xl",
                        "{t(\"uc-closing-title\")}"
                    }
                }
                div { class: "flex flex-wrap items-center gap-3",
                    DownloadButton {}
                    Link {
                        class: "action-spring rounded-full border border-border-strong bg-surface/60 px-4 py-2.5 text-sm font-medium text-text no-underline hover:border-text-muted hover:bg-surface",
                        to: Route::UseCasesPage {},
                        "{t(\"nav-use-cases\")} →"
                    }
                }
            }
        }
    }
}
