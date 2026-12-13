use dioxus::prelude::*;

use crate::Route;
use crate::demos;
use crate::feature_catalog::{FeatureGroup, FeatureItem, FeatureStage, StepMedia, all_features};
use crate::framework::{ClientSwitcherBar, ClientVariantStage};
use crate::hooks::{use_section_spy, use_video_chapters};
use crate::i18n::{t, t_or};
use crate::icons::DocIcon;
use crate::layout_guide::{FeatureChapterVideo, LayoutLayerGuide};
use crate::lightbox::{ExpandVideoButton, ExpandableImage};
use crate::live_components::LiveFeatureComponent;
use crate::mdx::render::{InlineText, MdxBlocks};
use crate::sidebar::{DocSidebar, SidebarGroup, SidebarItem, SidebarSubgroup};
use crate::site::{
    CopyButton, DownloadButton, SectionAnchorButton, SiteFooter, SiteNav, TryInVmuxButton,
    run_prompt_deep_link,
};
use crate::video_player::ChapterVideoPlayer;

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

fn subgroup_icon(label_key: &str) -> &'static str {
    match label_key {
        "features-sub-browsing" => "browser",
        "features-sub-layout" => "layout",
        "features-sub-env" => "themes-profiles",
        "features-sub-agents-providers" => "agents",
        "features-sub-agents-safety" => "vault",
        "features-sub-agents-tools" => "workflows",
        "features-sub-code-git" => "code-and-git",
        "features-sub-dev" => "terminal",
        "features-sub-security" => "remote",
        "features-sub-sdk" => "inspector",
        _ => "layout",
    }
}

#[component]
pub fn Features() -> Element {
    let index = build_feature_index(all_features());
    let ordered_items: Vec<&'static FeatureItem> = index
        .iter()
        .flat_map(|group| group.subgroups.iter())
        .flat_map(|subgroup| subgroup.items.iter().copied())
        .collect();
    let mut active_slug = use_signal(|| "clients".to_string());
    use_section_spy("[data-feature]", active_slug);
    let current_slug = active_slug();

    let mut sidebar_groups: Vec<SidebarGroup> = vec![crate::products::products_sidebar_group()];
    sidebar_groups.extend(index.iter().map(|bucket| {
        SidebarGroup {
            label: Some(t(bucket.group.label()).to_string()),
            subgroups: bucket
                .subgroups
                .iter()
                .map(|subgroup| SidebarSubgroup {
                    label: Some(t(subgroup.label_key).to_string()),
                    icon_slug: Some(subgroup_icon(subgroup.label_key).to_string()),
                    rail: true,
                    items: subgroup
                        .items
                        .iter()
                        .copied()
                        .map(|item| SidebarItem {
                            slug: item.slug.clone(),
                            icon_slug: None,
                            label: t_or(&format!("feat-{}-title", item.slug), &item.title),
                            nested: false,
                        })
                        .collect(),
                })
                .collect(),
        }
    }));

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
                        div { class: "mt-7 flex flex-wrap items-center gap-3",
                            a {
                                class: "vmux-primary-action action-spring inline-flex items-center gap-2 rounded-full px-5 py-2.5 text-sm font-medium no-underline hover:-translate-y-0.5 active:translate-y-0 active:scale-[0.97]",
                                href: "#quickstart",
                                "{t(\"fw-nav-quickstart\")} →"
                            }
                            a {
                                class: "action-spring rounded-full border border-border-strong bg-surface/60 px-4 py-2.5 text-sm font-medium text-text no-underline hover:border-text-muted hover:bg-surface",
                                href: "#clients",
                                "{t(\"nav-products\")}"
                            }
                        }
                    }
                }

                div { class: "mx-auto max-w-6xl px-6 lg:grid lg:grid-cols-[15rem_minmax(0,1fr)] lg:gap-12",
                    DocSidebar {
                        aria_label: "Feature categories".to_string(),
                        groups: sidebar_groups,
                        active_slug: current_slug,
                        on_select: move |slug| active_slug.set(slug),
                    }

                    div { class: "min-w-0 divide-y divide-border",
                        crate::products::ProductFeatureSections {}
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
        ("layout", 3) => "Ctrl+B % · \"",
        ("layout", 4) => "⌘N · ⌘⇧J/K",
        ("layout", 5) => "⌘⇧S",
        ("command-bar", 0) => "⌘K · ⌘P",
        ("command-bar", 1) => "⌘L",
        ("command-bar", 2) => "⌘/",
        ("command-bar", 3) => "vmux://shortcuts/",
        ("themes-profiles", 0) => "⌘,",
        _ => "",
    }
}

fn feature_try_url(item: &FeatureItem, command: Option<&str>) -> Option<String> {
    if let Some(url) = item.try_url.as_deref() {
        return Some(url.to_string());
    }
    command.map(run_prompt_deep_link)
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
    if let Some(entry) = data.find_recorded(demo_slug) {
        return (entry.video_url(base), entry.poster_url(base));
    }
    ("/vmux-demo.mp4".to_string(), fallback_poster.to_string())
}

#[component]
fn FeatureSection(item: &'static FeatureItem) -> Element {
    let mut active_step = use_signal(|| 0usize);
    let mut active_client = use_signal(|| 0usize);
    let step_progress = use_signal(|| 0.0f64);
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
            active_client() == 0,
        );
    }
    let current = active_step().min(item.steps.len().saturating_sub(1));
    let title = t_or(&format!("feat-{}-title", item.slug), &item.title);
    let lead = t_or(&format!("feat-{}-lead", item.slug), &item.lead);
    let localized_cmd = item
        .command
        .as_deref()
        .map(|cmd| t_or(&format!("feat-{}-cmd", item.slug), cmd));
    let try_url = feature_try_url(item, localized_cmd.as_deref());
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
                    h2 { class: "group/heading flex items-center gap-2 text-2xl font-semibold tracking-[-0.02em] text-text sm:text-3xl",
                        span { InlineText { text: title } }
                        SectionAnchorButton { id: item.slug.clone() }
                    }
                    p { class: "mt-2 max-w-2xl text-sm leading-relaxed text-text-muted sm:text-base",
                        InlineText { text: lead }
                    }
                }
                if item.command.is_none()
                    && let Some(url) = try_url.clone()
                {
                    TryInVmuxButton { url }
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
                        if let Some(url) = try_url {
                            TryInVmuxButton { url }
                        }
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
            {
                let is_chapter_video = matches!(item.stage, FeatureStage::ChapterVideo { .. });
                let step_video_entry = if matches!(item.stage, FeatureStage::StepMedia) {
                    item.steps
                        .get(current)
                        .and_then(|s| s.media.as_ref())
                        .and_then(|m| match m {
                            StepMedia::Video { demo_slug, .. } => demos::catalog().find(demo_slug),
                            StepMedia::Screenshot { .. } => None,
                        })
                } else {
                    None
                };
                let use_right_step_rail =
                    item.steps.len() > 1 && !is_chapter_video && step_video_entry.is_none();
                rsx! {
            div { class: "mt-6 space-y-3",
                if item.steps.len() > 1 && !is_chapter_video && !use_right_step_rail {
                    div { class: "flex flex-wrap items-center gap-1.5",
                        for (idx, step) in item.steps.iter().enumerate() {
                            {
                                let shortcut = step
                                    .shortcut
                                    .as_deref()
                                    .filter(|s| !s.is_empty())
                                    .unwrap_or_else(|| step_shortcut(&item.slug, idx));
                                rsx! {
                                    button {
                                        r#type: "button",
                                        aria_pressed: if idx == current { "true" } else { "false" },
                                        class: if idx == current {
                                            "action-spring relative inline-flex cursor-pointer items-center gap-2 overflow-hidden rounded-full border border-border-strong bg-surface px-3 py-1.5 text-xs font-medium text-text shadow-xs"
                                        } else {
                                            "action-spring relative inline-flex cursor-pointer items-center gap-2 overflow-hidden rounded-full border border-border bg-bg px-3 py-1.5 text-xs font-medium text-text-muted hover:border-border-strong hover:text-text"
                                        },
                                        onclick: move |_| active_step.set(idx),
                                        span {
                                            InlineText { text: t_or(&format!("feat-{}-s{}-head", item.slug, idx + 1), &step.head) }
                                        }
                                        if !shortcut.is_empty() {
                                            kbd { class: "rounded border border-border bg-code-bg px-1 py-0.5 font-mono text-[10px] text-text-faint",
                                                "{shortcut}"
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                div {
                    class: if use_right_step_rail {
                        "grid gap-6 lg:grid-cols-[minmax(0,1fr)_18.5rem] lg:items-start"
                    } else {
                        ""
                    },
                    div { class: "min-w-0",
                        if let FeatureStage::LiveComponent(name) = &item.stage {
                            LiveFeatureComponent {
                                name: name.clone(),
                                active_step: current,
                            }
                        } else if let Some(entry) = step_video_entry {
                            ChapterVideoPlayer {
                                key: "{entry.slug}",
                                entry,
                                media_base_url: demos::catalog().effective_media_base_url().to_string(),
                                always_mounted: false,
                                side_chapters: entry.chapters.len() > 1,
                            }
                        } else if let FeatureStage::ChapterVideo { video_id, demo_slug, poster, alt } = &item.stage {
                            {
                                let (src, resolved_poster) = feature_video_urls(demo_slug, poster);
                                let starts = feature_video_starts(demo_slug);
                                let shortcuts: Vec<&'static str> = item
                                    .steps
                                    .iter()
                                    .enumerate()
                                    .map(|(idx, step)| {
                                        step.shortcut
                                            .as_deref()
                                            .filter(|s| !s.is_empty())
                                            .unwrap_or_else(|| step_shortcut(&item.slug, idx))
                                    })
                                    .collect();
                                rsx! {
                                    FeatureChapterVideo {
                                        item,
                                        video_id: video_id.clone(),
                                        src,
                                        poster: resolved_poster,
                                        alt: alt.clone(),
                                        stage_tone,
                                        starts,
                                        shortcuts,
                                        active_step,
                                        step_progress,
                                    }
                                }
                            }
                        } else {
                            div { class: "{stage_tone} relative",
                                div { class: "media-window group relative",
                                    match &item.stage {
                                        FeatureStage::LiveComponent(_) | FeatureStage::ChapterVideo { .. } => rsx! {},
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
                                                            class: "media-blur-reveal block h-full w-full cursor-pointer object-cover",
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
                                                        ExpandVideoButton {
                                                            src: src.clone(),
                                                            poster: resolved_poster.clone(),
                                                            alt: alt.clone(),
                                                            video_id: Some(video_id.clone()),
                                                        }
                                                    }
                                                }
                                                Some(StepMedia::Screenshot { src, alt }) => {
                                                    rsx! {
                                                        ExpandableImage {
                                                            key: "{src}",
                                                            src: src.clone(),
                                                            alt: alt.clone(),
                                                            class: "media-blur-reveal block h-full w-full object-cover".to_string(),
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
                                                    class: "media-blur-reveal block h-full w-full object-cover".to_string(),
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }

                    if use_right_step_rail {
                        ol {
                            role: "group",
                            aria_label: "Feature steps",
                            class: "m-0 flex list-none flex-col border-l border-border",
                            for (idx, step) in item.steps.iter().enumerate() {
                                {
                                    let shortcut = step
                                        .shortcut
                                        .as_deref()
                                        .filter(|s| !s.is_empty())
                                        .unwrap_or_else(|| step_shortcut(&item.slug, idx));
                                    let head = t_or(&format!("feat-{}-s{}-head", item.slug, idx + 1), &step.head);
                                    let detail = t_or(&format!("feat-{}-s{}-detail", item.slug, idx + 1), &step.detail);
                                    rsx! {
                                        li {
                                            button {
                                                r#type: "button",
                                                aria_pressed: if idx == current { "true" } else { "false" },
                                                class: if idx == current {
                                                    "-ml-px relative flex w-full cursor-pointer items-baseline gap-3 border-l-2 border-text py-2.5 pl-4 pr-2 text-left transition-colors duration-150 focus:outline-none focus-visible:ring-1 focus-visible:ring-text/40"
                                                } else {
                                                    "-ml-px relative flex w-full cursor-pointer items-baseline gap-3 border-l-2 border-transparent py-2.5 pl-4 pr-2 text-left transition-colors duration-150 hover:border-border-strong focus:outline-none focus-visible:ring-1 focus-visible:ring-text/40"
                                                },
                                                onclick: move |_| active_step.set(idx),
                                                span {
                                                    class: if idx == current {
                                                        "shrink-0 font-mono text-[11px] text-text"
                                                    } else {
                                                        "shrink-0 font-mono text-[11px] text-text-faint"
                                                    },
                                                    "0{idx + 1}"
                                                }
                                                div { class: "min-w-0 flex-1",
                                                    div { class: "flex flex-wrap items-baseline gap-2",
                                                        p {
                                                            class: if idx == current {
                                                                "text-sm font-medium text-text"
                                                            } else {
                                                                "text-sm font-medium text-text-muted"
                                                            },
                                                            InlineText { text: head }
                                                        }
                                                        if !shortcut.is_empty() {
                                                            kbd { class: "rounded border border-border bg-code-bg px-1 py-0.5 font-mono text-[10px] text-text-faint",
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
                                                                InlineText { text: detail }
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

                if item.slug == "layout" {
                    LayoutLayerGuide { active_step: current }
                } else if item.steps.len() > 1
                    && !is_chapter_video
                    && !use_right_step_rail
                    && let Some(step) = item.steps.get(current)
                {
                    p { class: "max-w-2xl text-xs leading-relaxed text-text-muted sm:text-sm",
                        InlineText { text: t_or(&format!("feat-{}-s{}-detail", item.slug, current + 1), &step.detail) }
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

            if !item.links.is_empty() {
                div { class: "mt-3 flex flex-wrap gap-x-4 gap-y-1.5 text-xs",
                    for (label, icon, href) in &item.links {
                        a {
                            class: "action-spring group inline-flex items-center gap-1.5 text-text-muted no-underline transition-colors hover:text-text active:scale-[0.98]",
                            href: "{crate::i18n::localize_href(href)}",
                            span { class: "text-text-faint transition-colors group-hover:text-text-muted",
                                DocIcon { slug: icon.clone() }
                            }
                            {crate::site::related_link_label(href, label)}
                            span { class: "inline-block text-text-faint transition-transform duration-200 group-hover:translate-x-0.5 group-hover:text-text-muted", "→" }
                        }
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
