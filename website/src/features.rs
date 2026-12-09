use dioxus::prelude::*;

use crate::Route;
use crate::demos;
use crate::feature_catalog::{FeatureGroup, FeatureItem, FeatureStage, StepMedia, all_features};
use crate::framework::{ClientSwitcherBar, ClientVariantStage};
use crate::hooks::{seek_video, use_section_spy, use_video_chapters};
use crate::i18n::{t, t_or};
use crate::icons::DocIcon;
use crate::interactive_demos::InteractiveDemoStage;
use crate::lightbox::ExpandableImage;
use crate::mdx::render::{InlineText, MdxBlocks};
use crate::site::{
    CopyButton, DownloadButton, SIDEBAR_LINK_ACTIVE, SIDEBAR_LINK_IDLE, SiteFooter, SiteNav,
    TryInVmuxButton, run_prompt_deep_link,
};

struct FeatureSubgroupBucket {
    label_key: &'static str,
    items: Vec<&'static FeatureItem>,
}

struct FeatureGroupBucket {
    group: FeatureGroup,
    subgroups: Vec<FeatureSubgroupBucket>,
}

fn build_feature_index(features: &'static [FeatureItem]) -> Vec<FeatureGroupBucket> {
    let mut groups = Vec::new();
    for &group in FeatureGroup::ALL {
        let mut subgroups: Vec<FeatureSubgroupBucket> = Vec::new();
        for entry in features.iter().filter(|item| item.group == group) {
            if let Some(bucket) = subgroups
                .iter_mut()
                .find(|bucket| bucket.label_key == entry.subgroup.as_str())
            {
                bucket.items.push(entry);
            } else {
                subgroups.push(FeatureSubgroupBucket {
                    label_key: entry.subgroup.as_str(),
                    items: vec![entry],
                });
            }
        }
        if !subgroups.is_empty() {
            groups.push(FeatureGroupBucket { group, subgroups });
        }
    }
    groups
}

#[component]
pub fn Features() -> Element {
    let index = build_feature_index(all_features());
    let ordered_items: Vec<&'static FeatureItem> = index
        .iter()
        .flat_map(|group| group.subgroups.iter())
        .flat_map(|subgroup| subgroup.items.iter().copied())
        .collect();
    let first_slug = ordered_items
        .first()
        .map(|item| item.slug.clone())
        .unwrap_or_default();
    let mut active_slug = use_signal(|| first_slug);
    use_section_spy("[data-feature]", active_slug);
    let current_slug = active_slug();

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
                    }
                }

                div { class: "mx-auto max-w-6xl px-6 lg:grid lg:grid-cols-[15rem_minmax(0,1fr)] lg:gap-12",
                    aside { class: "hidden lg:block lg:border-r lg:border-border lg:pr-6",
                        nav {
                            aria_label: "Feature categories",
                            class: "scrollbar-hidden sticky top-20 max-h-[calc(100vh-5rem)] overflow-y-auto py-10",
                            for bucket in &index {
                                div { class: "mb-6 last:mb-0",
                                    p { class: "mb-2 px-3 font-mono text-[11px] uppercase tracking-[0.14em] text-text-faint",
                                        "{t(bucket.group.label())}"
                                    }
                                    for subgroup in &bucket.subgroups {
                                        div { class: "mb-3 last:mb-0",
                                            p { class: "mb-1 px-3 font-mono text-[10px] tracking-[0.06em] text-text-faint/80",
                                                "{t(subgroup.label_key)}"
                                            }
                                            ul { class: "space-y-0.5 pl-1",
                                                for item in subgroup.items.iter().copied() {
                                                    li {
                                                        a {
                                                            class: if current_slug == item.slug {
                                                                SIDEBAR_LINK_ACTIVE
                                                            } else {
                                                                SIDEBAR_LINK_IDLE
                                                            },
                                                            href: "#{item.slug}",
                                                            "data-sidebar-slug": "{item.slug}",
                                                            onclick: move |_| active_slug.set(item.slug.clone()),
                                                            DocIcon { slug: item.icon_slug.clone() }
                                                            span { class: "truncate", {t_or(&format!("cap-{}", item.slug), &item.title)} }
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

                    div { class: "divide-y divide-border",
                        for item in ordered_items {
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
        ("layout", 0) => "⌘⇧N",
        ("layout", 1) => "Ctrl+B s",
        ("layout", 2) => "⌘T",
        ("layout", 3) => "⌘D · Ctrl+B %",
        ("layout", 4) => "⌘N · ⌘⇧J/K",
        ("layout-chrome", 0) => "⌘L",
        ("layout-chrome", 1) => "⌘B",
        ("command-bar", 0) => "⌘K · ⌘P",
        ("command-bar", 1) => "⌘L",
        ("command-bar", 2) => "⌘/",
        ("command-bar", 3) => "vmux://shortcuts/",
        ("themes-profiles", 0) => "⌘,",
        _ => "",
    }
}

fn feature_try_url(slug: &str, command: Option<&str>) -> String {
    if let Some(cmd) = command {
        return run_prompt_deep_link(cmd);
    }
    match slug {
        "start-page" => "vmux://start/".to_string(),
        "layout" | "layout-chrome" => run_prompt_deep_link(
            "Create a new Space, split Browser beside Knowledge and Terminal, and stack a second page",
        ),
        "command-bar" => "vmux://shortcuts/".to_string(),
        "knowledge" => "vmux://knowledge/".to_string(),
        "study-pdf" => "vmux://pdf/".to_string(),
        "bookmarks" => run_prompt_deep_link("Show my pinned bookmarks and saved pages"),
        "history" => "vmux://history/".to_string(),
        "extensions" | "themes-profiles" | "remote" => "vmux://settings/".to_string(),
        "workspace" | "approvals" => "vmux://sessions/".to_string(),
        "agents" => "vmux://tools/acp".to_string(),
        "workflows" => "vmux://workflows/".to_string(),
        "code-and-git" => {
            run_prompt_deep_link("Open the repository files and show git status and diffs")
        }
        "terminal-vm" => "vmux://vm/docker/containers".to_string(),
        "tasks" => "vmux://tasks/".to_string(),
        "http-sql" => "vmux://http/".to_string(),
        "compare-sessions" | "offline-spaces" => "vmux://start/".to_string(),
        "simulator" => "vmux://simulator/".to_string(),
        "vault" => "vmux://vault/".to_string(),
        "inspector" => "vmux://debug/".to_string(),
        "ui-gallery" => "vmux://ui/".to_string(),
        _ => "vmux://start/".to_string(),
    }
}

fn feature_video_starts(demo_slug: &str) -> Vec<f64> {
    demos::catalog()
        .find(demo_slug)
        .map(|entry| entry.chapters.iter().map(|c| c.start_sec).collect())
        .filter(|starts: &Vec<f64>| !starts.is_empty())
        .unwrap_or_else(|| vec![0.0])
}

fn feature_video_urls(demo_slug: &str, fallback_poster: &str) -> (String, String) {
    let data = demos::catalog();
    let base = data.effective_media_base_url();
    if let Some(entry) = data.find(demo_slug) {
        return (entry.video_url(base), entry.poster_url(base));
    }
    ("/vmux-demo.mp4".to_string(), fallback_poster.to_string())
}

#[component]
fn FeatureSection(item: &'static FeatureItem) -> Element {
    let mut active_step = use_signal(|| 0usize);
    let mut active_client = use_signal(|| 0usize);
    let mut step_progress = use_signal(|| 0.0f64);
    if let FeatureStage::ChapterVideo {
        video_id,
        demo_slug,
        ..
    } = &item.stage
    {
        use_video_chapters(
            video_id,
            feature_video_starts(demo_slug),
            active_step,
            step_progress,
        );
    }
    let current = active_step().min(item.steps.len().saturating_sub(1));
    let title = t_or(&format!("feat-{}-title", item.slug), &item.title);
    let lead = t_or(&format!("feat-{}-lead", item.slug), &item.lead);
    let localized_cmd = item
        .command
        .as_deref()
        .map(|cmd| t_or(&format!("feat-{}-cmd", item.slug), cmd));
    let try_url = feature_try_url(&item.slug, localized_cmd.as_deref());
    let stage_tone = match item.group {
        FeatureGroup::Workspace => "media-stage media-stage-workspace",
        FeatureGroup::Agents => "media-stage media-stage-agents",
        FeatureGroup::Tools => "media-stage media-stage-tools",
    };

    let section_cls = if item.command.is_none() {
        "group/try scroll-mt-24 py-12 sm:py-16"
    } else {
        "scroll-mt-24 py-12 sm:py-16"
    };

    rsx! {
        section { id: "{item.slug}", "data-feature": "{item.slug}", class: "{section_cls}",
            div { class: "flex flex-wrap items-start justify-between gap-4",
                div { class: "min-w-0 flex-1",
                    h2 { class: "text-2xl font-semibold tracking-[-0.02em] text-text sm:text-3xl",
                        InlineText { text: title }
                    }
                    p { class: "mt-2 max-w-2xl text-sm leading-relaxed text-text-muted sm:text-base",
                        InlineText { text: lead }
                    }
                }
                if item.command.is_none() {
                    TryInVmuxButton { url: try_url.clone() }
                }
            }

            if let Some(cmd) = localized_cmd {
                div { class: "group group/try mt-5 flex items-center justify-between gap-3 rounded-xl border border-border-strong bg-code-bg px-4 py-2.5",
                    code { class: "min-w-0 truncate font-mono text-xs text-text sm:text-sm",
                        "{cmd}"
                    }
                    div { class: "flex shrink-0 items-center gap-2",
                        CopyButton {
                            text: cmd,
                            toast_message: t("toast-command-copied").to_string(),
                        }
                        TryInVmuxButton { url: try_url }
                    }
                }
            }

            if !item.variants.is_empty() {
                {
                    let mut clients = vec!["Desktop"];
                    for variant in &item.variants {
                        clients.push(variant.client.label());
                    }
                    rsx! {
                        div { class: "mt-5",
                            ClientSwitcherBar {
                                clients,
                                active: active_client(),
                                onselect: move |idx| active_client.set(idx),
                            }
                        }
                    }
                }
            }

            if active_client() > 0
                && let Some(variant) = item.variants.get(active_client() - 1)
            {
                div { class: "mt-4",
                    ClientVariantStage { variant: variant.clone() }
                }
            } else {
            div { class: "mt-6 grid gap-6 lg:grid-cols-[minmax(0,1fr)_18.5rem] lg:items-start",
                div { class: "{stage_tone}",
                    div { class: "media-window",
                        match &item.stage {
                            FeatureStage::ChapterVideo { video_id, demo_slug, poster, alt } => {
                                let (src, resolved_poster) = feature_video_urls(demo_slug, poster);
                                let click_video_id = video_id.as_str();
                                rsx! {
                                    video {
                                        id: "{video_id}",
                                        class: "block h-auto w-full cursor-pointer",
                                        src: "{src}",
                                        poster: "{resolved_poster}",
                                        autoplay: true,
                                        muted: true,
                                        r#loop: true,
                                        playsinline: true,
                                        preload: "metadata",
                                        aria_label: "{alt}",
                                        onclick: move |_| crate::video_hooks::toggle_play(click_video_id),
                                    }
                                }
                            }
                            FeatureStage::StepMedia => {
                                match item.steps.get(current).and_then(|s| s.media.as_ref()) {
                                    Some(StepMedia::Video { demo_slug, poster, alt }) => {
                                        let (src, resolved_poster) = feature_video_urls(demo_slug, poster);
                                        let video_id = format!("features-{}-step-{}", item.slug, current + 1);
                                        let click_id = video_id.clone();
                                        rsx! {
                                            video {
                                                key: "{video_id}",
                                                id: "{video_id}",
                                                class: "animate-panel-reveal block h-auto w-full cursor-pointer",
                                                src: "{src}",
                                                poster: "{resolved_poster}",
                                                autoplay: true,
                                                muted: true,
                                                r#loop: true,
                                                playsinline: true,
                                                preload: "metadata",
                                                aria_label: "{alt}",
                                                onclick: move |_| crate::video_hooks::toggle_play(&click_id),
                                            }
                                        }
                                    }
                                    Some(StepMedia::Screenshot { src, alt }) => {
                                        rsx! {
                                            ExpandableImage {
                                                key: "{src}",
                                                src: src.clone(),
                                                alt: alt.clone(),
                                                class: "animate-panel-reveal block h-auto w-full".to_string(),
                                            }
                                        }
                                    }
                                    Some(StepMedia::Component { kind, alt }) => {
                                        rsx! {
                                            InteractiveDemoStage {
                                                key: "{kind.slug()}",
                                                kind: *kind,
                                                alt: alt.clone(),
                                            }
                                        }
                                    }
                                    None => rsx! {},
                                }
                            }
                            FeatureStage::StepScreenshots(frames) => {
                                let (src, alt) = frames
                                    .get(current)
                                    .or_else(|| frames.first())
                                    .map(|(s, a)| (s.as_str(), a.as_str()))
                                    .unwrap_or(("/screenshots/workspace-overview.png", "Vmux workspace"));
                                rsx! {
                                    ExpandableImage {
                                        src: src.to_string(),
                                        alt: alt.to_string(),
                                        class: "animate-panel-reveal block h-auto w-full".to_string(),
                                    }
                                }
                            }
                        }
                    }
                }

                ol { class: "m-0 flex list-none flex-col border-l border-border",
                    for (idx, step) in item.steps.iter().enumerate() {
                        {
                            let is_video = matches!(item.stage, FeatureStage::ChapterVideo { .. });
                            let fill_pct = if !is_video || idx < current {
                                100.0
                            } else if idx == current {
                                (step_progress() * 100.0).clamp(0.0, 100.0)
                            } else {
                                0.0
                            };
                            let shortcut = step
                                .shortcut
                                .as_deref()
                                .filter(|s| !s.is_empty())
                                .unwrap_or_else(|| step_shortcut(&item.slug, idx));
                            rsx! {
                                li {
                                    button {
                                        r#type: "button",
                                        aria_pressed: if idx == current { "true" } else { "false" },
                                        class: "-ml-px relative flex w-full cursor-pointer items-baseline gap-3 border-l-2 border-transparent py-2.5 pl-4 pr-2 text-left transition-colors duration-150 hover:border-border-strong focus:outline-none focus-visible:rounded-r-lg focus-visible:bg-surface/80",
                                        onclick: move |_| {
                                            active_step.set(idx);
                                            if let FeatureStage::ChapterVideo {
                                                video_id,
                                                demo_slug,
                                                ..
                                            } = &item.stage
                                            {
                                                step_progress.set(0.0);
                                                let starts = feature_video_starts(demo_slug);
                                                let sec = starts.get(idx).copied().unwrap_or(0.0);
                                                seek_video(video_id, sec);
                                            }
                                        },
                                        if idx == current {
                                            span {
                                                aria_hidden: "true",
                                                class: "pointer-events-none absolute -left-[2px] top-0 h-full w-[2px] bg-text/20",
                                            }
                                            span {
                                                aria_hidden: "true",
                                                class: "pointer-events-none absolute -left-[2px] top-0 w-[2px] bg-text will-change-[height]",
                                                style: "height: {fill_pct:.2}%",
                                            }
                                        }
                                        span { class: if idx == current { "shrink-0 font-mono text-[11px] text-text" } else { "shrink-0 font-mono text-[11px] text-text-faint" },
                                            "0{idx + 1}"
                                        }
                                        div { class: "min-w-0 flex-1",
                                            div { class: "flex items-baseline justify-between gap-2",
                                                p { class: if idx == current { "min-w-0 text-sm font-medium text-text" } else { "min-w-0 text-sm font-medium text-text-muted" },
                                                    InlineText { text: t_or(&format!("feat-{}-s{}-head", item.slug, idx + 1), &step.head) }
                                                }
                                                if !shortcut.is_empty() {
                                                    kbd { class: "shrink-0 rounded border border-border bg-code-bg px-1.5 py-0.5 font-mono text-[10px] text-text-faint",
                                                        "{shortcut}"
                                                    }
                                                }
                                            }
                                            div {
                                                class: if idx == current {
                                                    "grid grid-rows-[1fr] opacity-100 transition-[grid-template-rows,opacity] duration-300 ease-out"
                                                } else {
                                                    "grid grid-rows-[0fr] opacity-0 transition-[grid-template-rows,opacity] duration-300 ease-out"
                                                },
                                                div { class: "overflow-hidden",
                                                    p { class: "pt-1 text-xs leading-relaxed text-text-muted",
                                                        InlineText { text: t_or(&format!("feat-{}-s{}-detail", item.slug, idx + 1), &step.detail) }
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
            }

            if !item.extra_blocks.is_empty() {
                div { class: "mt-4",
                    MdxBlocks { blocks: item.extra_blocks.clone() }
                }
            }

            div { class: "mt-3 flex flex-wrap gap-x-4 gap-y-1.5 text-xs",
                for (label, icon, href) in &item.links {
                    a {
                        class: "action-spring group inline-flex items-center gap-1.5 text-text-muted no-underline transition-colors hover:text-text active:scale-[0.98]",
                        href: "{crate::i18n::localize_href(href)}",
                        span { class: "text-text-faint transition-colors group-hover:text-text-muted",
                            DocIcon { slug: icon.clone() }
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
                        to: Route::use_cases(crate::i18n::current_locale()),
                        "{t(\"nav-use-cases\")} →"
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_index_preserves_canonical_catalog_order() {
        let features = all_features();
        let index = build_feature_index(features);
        let indexed_slugs: Vec<&str> = index
            .iter()
            .flat_map(|group| group.subgroups.iter())
            .flat_map(|subgroup| subgroup.items.iter())
            .map(|item| item.slug.as_str())
            .collect();
        let catalog_slugs: Vec<&str> = features.iter().map(|item| item.slug.as_str()).collect();
        assert_eq!(indexed_slugs, catalog_slugs);
    }
}
