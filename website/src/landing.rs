use dioxus::prelude::*;

use crate::Route;
use crate::demos;
use crate::hooks::use_scroll_story;
use crate::i18n::{t, t_or};
use crate::icons::DocIcon;
use crate::lightbox::ExpandableImage;
use crate::markdown;
use crate::site::{
    CopyButton, DownloadButton, InstallCommand, SiteFooter, SiteNav, TryInVmuxButton,
    run_prompt_deep_link,
};
use crate::video_player::ChapterVideoPlayer;

const CLI_SNIPPET: &str = "vmux new my_app\nvmux serve --root my_app";

const HERO_PLAYLIST_SLUGS: &[&str] =
    &["hero", "shopping", "book-a-flight", "cooking", "containers"];

#[derive(Clone, PartialEq)]
struct PillarStepData {
    head: String,
    detail: String,
    screenshot: String,
    screenshot_alt: String,
}

struct PillarStep {
    head: &'static str,
    detail: &'static str,
    screenshot: &'static str,
    screenshot_alt: &'static str,
}

struct Pillar {
    index: &'static str,
    label: &'static str,
    title: &'static str,
    body: &'static str,
    steps: [PillarStep; 3],
    links: &'static [(&'static str, &'static str, &'static str)],
}

const PILLARS: &[Pillar] = &[
    Pillar {
        index: "01",
        label: "Browser",
        title: "A real Chromium browser built for side-by-side work",
        body: "Open live web pages, compare sources, keep bookmarks and reusable notes, and let agents see the exact pages on screen—from travel and research to localhost previews.",
        steps: [
            PillarStep {
                head: "Open live sites",
                detail: "Browse, split panes, and keep independent per-pane history.",
                screenshot: "/screenshots/usecase-flight.png",
                screenshot_alt: "Live Lisbon travel guide beside a Paris-to-Lisbon flight comparison shortlist in Vmux Desktop",
            },
            PillarStep {
                head: "Share page context",
                detail: "Agents inspect the exact Chromium view you are looking at.",
                screenshot: "/screenshots/browser-shared.png",
                screenshot_alt: "Live Chromium web page opened right beside an active Vmux agent session",
            },
            PillarStep {
                head: "Keep what matters",
                detail: "Save sources to Bookmarks and reusable summaries to Knowledge.",
                screenshot: "/screenshots/workspace-overview.png",
                screenshot_alt: "Browser, Sessions, and Knowledge notes side by side in one Vmux workspace",
            },
        ],
        links: &[
            ("Browser", "browser", "/features#browser"),
            ("Layout", "layout", "/features#layout"),
            ("Bookmarks", "bookmarks", "/features#bookmarks"),
            ("Knowledge", "knowledge", "/features#knowledge"),
        ],
    },
    Pillar {
        index: "02",
        label: "Agent",
        title: "Bring any ACP agent without lock-in",
        body: "Run Claude, Codex, Gemini, or custom ACP agents in persistent Sessions with explicit tool approvals, live browser context, and full visibility into every step.",
        steps: [
            PillarStep {
                head: "Prompt any ACP agent",
                detail: "Pick the right assistant per Session or Project with zero vendor lock-in.",
                screenshot: "/screenshots/workspace-overview.png",
                screenshot_alt: "Mistral Vibe ACP Session beside Git inline diffs and passing cargo test in Vmux Desktop",
            },
            PillarStep {
                head: "Approve tool calls",
                detail: "Review sensitive actions explicitly before they run.",
                screenshot: "/screenshots/agents-approval.png",
                screenshot_alt: "Claude Code ACP Session with explicit tool call approval controls in Vmux Desktop",
            },
            PillarStep {
                head: "Steer live results",
                detail: "Follow edits, diffs, and browser pages side by side in real time.",
                screenshot: "/screenshots/usecase-shopping.png",
                screenshot_alt: "Gemini CLI ACP Session comparing MacBook Pro beside live Apple Store checkout in Vmux Desktop",
            },
        ],
        links: &[
            ("Agents", "agents", "/features#agents"),
            ("Projects", "workspace", "/features#projects"),
            ("Layout", "layout", "/features#layout"),
        ],
    },
    Pillar {
        index: "03",
        label: "Tools",
        title: "Tools built around your work—starting with code",
        body: "Real tools right beside your browser and agent. Programming comes first—editor, terminal, Git, and Docker VMs—on an open workspace built to expand to video creators, photographers, office work, home cooking, travel planning, and whatever people need.",
        steps: [
            PillarStep {
                head: "Programming first",
                detail: "Native Code editor, Git diffs, local terminals, and built-in Docker VMs ready today.",
                screenshot: "/screenshots/usecase-make-a-pr.png",
                screenshot_alt: "Vmux Desktop showing live web preview, Rust Code Editor, and Terminal running cargo test",
            },
            PillarStep {
                head: "Everyday & creative tasks",
                detail: "Notes, bookmarks, trip & hotel planning, shopping comparisons, and recipes right beside the live web.",
                screenshot: "/screenshots/usecase-cooking.png",
                screenshot_alt: "Live recipe reference beside a 25-minute dinner plan and step order in Vmux Desktop",
            },
            PillarStep {
                head: "Built to expand",
                detail: "An open plugin harness designed to grow for video editors, photographers, office workflows, and custom tools.",
                screenshot: "/screenshots/containers-vm.png",
                screenshot_alt: "Built-in Apple Silicon Linux VM and Docker container workspace in Vmux Desktop",
            },
        ],
        links: &[
            ("Code Editor", "code-and-git", "/features#code-editor"),
            ("Git Review", "code-and-git", "/features#git"),
            ("Built-in Linux VM", "containers", "/features#linux-vm"),
            ("iOS Companion", "remote", "/features#remote"),
        ],
    },
];

const ACP_AGENTS: &[(&str, &str)] = &[
    ("Claude", "claude-color.svg"),
    ("Codex", "codex-color.svg"),
    ("Gemini", "gemini-color.svg"),
    ("Mistral", "mistral-color.svg"),
    ("GitHub Copilot", "githubcopilot.svg"),
    ("OpenCode", "opencode.svg"),
    ("Goose", "goose.svg"),
    ("Cline", "cline.svg"),
    ("Cursor", "cursor.svg"),
    ("Amp", "amp-color.svg"),
    ("Kiro", "kiro-color.svg"),
    ("Ollama", "ollama.svg"),
];

#[component]
pub fn Landing() -> Element {
    let active_chapter = use_signal(|| 0usize);
    use_scroll_story(active_chapter);

    rsx! {
        div { id: "top", class: "min-h-screen bg-bg text-text",
            SiteNav {}
            main {
                Hero {}
                Capabilities { active_chapter }
                UseCases {}
                FrameworkSection {}
            }
            SiteFooter {}
        }
    }
}

#[component]
fn Hero() -> Element {
    rsx! {
        section { class: "border-b border-border",
            div { class: "mx-auto max-w-6xl px-6 pb-20 pt-14 sm:pb-28 sm:pt-20",
                p { class: "font-mono text-xs uppercase tracking-[0.14em] text-text-faint",
                    "{t(\"hero-kicker\")}"
                }
                h1 { class: "mt-4 max-w-4xl font-display text-4xl font-semibold tracking-[-0.03em] text-text sm:text-6xl",
                    "{t(\"hero-title\")}"
                }
                p { class: "mt-5 max-w-2xl text-base leading-relaxed text-text-muted sm:text-lg",
                    "{t(\"hero-subtitle\")}"
                }
                div { class: "mt-8 flex flex-wrap items-center gap-3",
                    DownloadButton {}
                    InstallCommand {}
                    Link {
                        class: "action-spring group inline-flex items-center gap-1.5 rounded-full px-3.5 py-2 text-sm text-text-muted no-underline hover:bg-text/[0.06] hover:text-text active:scale-[0.97]",
                        to: Route::features(crate::i18n::current_locale()),
                        "{t(\"nav-features\")}"
                        span { class: "inline-block transition-transform duration-200 group-hover:translate-x-1", "→" }
                    }
                }
                DemoFrame {}
            }
        }
    }
}

#[component]
fn DemoFrame() -> Element {
    let data = demos::catalog();
    let media_base = data.effective_media_base_url().to_string();
    let playlist: Vec<&'static demos::DemoEntry> = HERO_PLAYLIST_SLUGS
        .iter()
        .filter_map(|slug| data.find(slug))
        .collect();
    let total = playlist.len().max(1);
    let mut active_idx = use_signal(|| 0usize);
    let current = active_idx() % total;
    let active_entry = playlist.get(current).copied().unwrap_or(&data.hero);

    rsx! {
        figure {
            id: "demo",
            class: "mt-12 scroll-mt-24",
            div { class: "mb-4 flex flex-wrap items-center justify-between gap-3",
                div { class: "flex flex-wrap items-center gap-1.5",
                    for (idx, item) in playlist.iter().enumerate() {
                        button {
                            r#type: "button",
                            aria_pressed: if idx == current { "true" } else { "false" },
                            class: if idx == current {
                                "action-spring inline-flex cursor-pointer items-center gap-1.5 rounded-full border border-border-strong bg-text/[0.08] px-3 py-1 text-xs font-medium text-text focus:outline-none focus-visible:ring-1 focus-visible:ring-text/50"
                            } else {
                                "action-spring inline-flex cursor-pointer items-center gap-1.5 rounded-full border border-border bg-surface/60 px-3 py-1 text-xs font-medium text-text-muted hover:border-border-strong hover:text-text focus:outline-none focus-visible:ring-1 focus-visible:ring-text/50"
                            },
                            onclick: move |_| active_idx.set(idx),
                            DocIcon { slug: item.icon_slug.clone() }
                            {t_or(
                                &format!("demo-{}-short", item.slug),
                                &t_or(&format!("demo-{}-title", item.slug), &item.title),
                            )}
                        }
                    }
                }
                div { class: "flex items-center gap-1.5",
                    button {
                        r#type: "button",
                        aria_label: "{t(\"ui-prev\")}",
                        class: "action-spring inline-flex h-8 w-8 cursor-pointer items-center justify-center rounded-full border border-border bg-surface/60 text-text-muted hover:border-border-strong hover:text-text focus:outline-none focus-visible:ring-1 focus-visible:ring-text/50 active:scale-[0.95]",
                        onclick: move |_| active_idx.set((current + total - 1) % total),
                        svg {
                            class: "h-3.5 w-3.5",
                            view_box: "0 0 24 24",
                            fill: "none",
                            stroke: "currentColor",
                            stroke_width: "2",
                            stroke_linecap: "round",
                            stroke_linejoin: "round",
                            "aria-hidden": "true",
                            path { d: "M15 18l-6-6 6-6" }
                        }
                    }
                    button {
                        r#type: "button",
                        aria_label: "{t(\"ui-next\")}",
                        class: "action-spring inline-flex h-8 w-8 cursor-pointer items-center justify-center rounded-full border border-border bg-surface/60 text-text-muted hover:border-border-strong hover:text-text focus:outline-none focus-visible:ring-1 focus-visible:ring-text/50 active:scale-[0.95]",
                        onclick: move |_| active_idx.set((current + 1) % total),
                        svg {
                            class: "h-3.5 w-3.5",
                            view_box: "0 0 24 24",
                            fill: "none",
                            stroke: "currentColor",
                            stroke_width: "2",
                            stroke_linecap: "round",
                            stroke_linejoin: "round",
                            "aria-hidden": "true",
                            path { d: "M9 18l6-6-6-6" }
                        }
                    }
                }
            }
            ChapterVideoPlayer {
                key: "{active_entry.slug}",
                entry: active_entry,
                media_base_url: media_base,
                always_mounted: true,
                side_chapters: true,
                on_ended: move |_| active_idx.set((current + 1) % total),
            }
        }
    }
}

fn pillar_steps(pillar: &Pillar) -> Vec<PillarStepData> {
    pillar
        .steps
        .iter()
        .enumerate()
        .map(|(step_idx, step)| {
            let head_key = format!("pillar-{}-s{}-head", pillar.index, step_idx + 1);
            let detail_key = format!("pillar-{}-s{}-detail", pillar.index, step_idx + 1);
            PillarStepData {
                head: t_or(&head_key, step.head),
                detail: t_or(&detail_key, step.detail),
                screenshot: step.screenshot.to_string(),
                screenshot_alt: step.screenshot_alt.to_string(),
            }
        })
        .collect()
}

fn agent_showcase_preview(name: &str) -> Option<(&'static str, &'static str)> {
    match name {
        "Mistral" => Some((
            "/screenshots/workspace-overview.png",
            "Mistral Vibe ACP Session beside Git diffs, cargo test, and GitHub PR in Vmux Desktop",
        )),
        "Claude" => Some((
            "/screenshots/usecase-cooking.png",
            "Claude Code ACP Session beside live recipe videos and Knowledge checklist in Vmux Desktop",
        )),
        "Codex" => Some((
            "/screenshots/usecase-flight.png",
            "Codex ACP Session comparing Paris-to-Lisbon flights beside Knowledge shortlist in Vmux Desktop",
        )),
        "Gemini" => Some((
            "/screenshots/usecase-shopping.png",
            "Gemini CLI ACP Session comparing laptops beside live Apple Store Buy page in Vmux Desktop",
        )),
        _ => None,
    }
}

#[component]
fn Capabilities(mut active_chapter: Signal<usize>) -> Element {
    let current = active_chapter().min(PILLARS.len() - 1);
    let active_pillar = &PILLARS[current];
    let mut selected_agent = use_signal(|| Option::<&'static str>::None);

    rsx! {
        section { class: "relative border-b border-border",
            div { class: "mx-auto max-w-6xl px-6 py-20 sm:py-28",
                div { class: "max-w-2xl",
                    p { class: "font-mono text-xs uppercase tracking-[0.14em] text-text-faint",
                        "{t(\"layers-kicker\")}"
                    }
                    h2 { class: "mt-3 text-3xl font-semibold tracking-[-0.02em] text-text sm:text-4xl",
                        "{t(\"layers-title\")}"
                    }
                }
                div {
                    "data-story-root": "true",
                    class: "mt-14 grid gap-12 lg:grid-cols-[0.95fr_1.05fr] lg:items-start lg:gap-16 sm:mt-20",
                    div { class: "relative lg:pl-7",
                        div {
                            aria_hidden: "true",
                            class: "hidden lg:block absolute bottom-8 left-0 top-8 w-px bg-border",
                            div {
                                "data-story-rail": "true",
                                class: "story-rail-fill h-full w-full bg-text",
                            }
                        }
                        div { class: "space-y-16 lg:space-y-28",
                            for (idx, pillar) in PILLARS.iter().enumerate() {
                                StoryChapter {
                                    idx,
                                    active: current == idx,
                                    index: pillar.index.to_string(),
                                    label: t_or(&format!("pillar-{}-label", pillar.index), pillar.label),
                                    show_agents: pillar.index == "02",
                                    selected_agent: selected_agent(),
                                    on_select_agent: move |name: &'static str| {
                                        active_chapter.set(1);
                                        selected_agent.set(Some(name));
                                    },
                                    title: t_or(&format!("pillar-{}-title", pillar.index), pillar.title),
                                    body: t_or(&format!("pillar-{}-body", pillar.index), pillar.body),
                                    steps: pillar_steps(pillar),
                                    links: pillar
                                        .links
                                        .iter()
                                        .map(|(text, slug, href)| {
                                            (
                                                crate::site::related_link_label(href, text),
                                                slug.to_string(),
                                                crate::i18n::localize_href(href),
                                            )
                                        })
                                        .collect(),
                                    on_focus: move |_| {
                                        active_chapter.set(idx);
                                        if idx != 1 {
                                            selected_agent.set(None);
                                        }
                                    },
                                }
                            }
                        }
                    }
                    div { class: "hidden lg:block lg:sticky lg:top-28",
                        div {
                            "data-story-stage": "true",
                            class: "story-stage-drift",
                            StickyVisualStage {
                                key: "{current}",
                                index: active_pillar.index.to_string(),
                                label: active_pillar.label.to_string(),
                                steps: pillar_steps(active_pillar),
                                override_preview: if current == 1 {
                                    selected_agent().and_then(agent_showcase_preview)
                                } else {
                                    None
                                },
                                on_step_click: move |_| selected_agent.set(None),
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn StoryChapter(
    idx: usize,
    active: bool,
    index: String,
    label: String,
    show_agents: bool,
    selected_agent: Option<&'static str>,
    on_select_agent: EventHandler<&'static str>,
    title: String,
    body: String,
    steps: Vec<PillarStepData>,
    links: Vec<(String, String, String)>,
    on_focus: EventHandler<()>,
) -> Element {
    let chapter_tone = if active {
        "opacity-100"
    } else {
        "lg:opacity-45 lg:hover:opacity-85"
    };

    rsx! {
        article {
            "data-story-step": "{idx}",
            class: "relative cursor-pointer transition-opacity duration-300 {chapter_tone} lg:py-8",
            onmouseenter: move |_| on_focus.call(()),
            onclick: move |_| on_focus.call(()),
            p { class: if active { "font-mono text-xs uppercase tracking-[0.14em] text-text" } else { "font-mono text-xs uppercase tracking-[0.14em] text-text-faint" },
                "{index} — {label}"
            }
            h3 { class: "mt-4 text-2xl font-semibold tracking-[-0.02em] text-text sm:text-3xl",
                "{title}"
            }
            p { class: "mt-4 text-base leading-relaxed text-text-muted",
                "{body}"
            }
            if show_agents {
                AcpAgentLogos {
                    selected_agent,
                    on_select_agent,
                }
            }
            div { class: "mt-7 flex flex-wrap gap-x-5 gap-y-2 text-sm",
                for (text, slug, href) in links {
                    a {
                        class: "action-spring group inline-flex items-center gap-1.5 font-medium text-link no-underline hover:text-link-hover active:scale-[0.98]",
                        href: "{href}",
                        DocIcon { slug }
                        "{text}"
                        span { class: "inline-block transition-transform duration-200 group-hover:translate-x-1", "→" }
                    }
                }
            }
            div { class: "mt-8 lg:hidden",
                StickyVisualStage {
                    index,
                    label,
                    steps,
                    override_preview: if show_agents {
                        selected_agent.and_then(agent_showcase_preview)
                    } else {
                        None
                    },
                    on_step_click: move |_| {},
                }
            }
        }
    }
}

#[component]
fn StickyVisualStage(
    index: String,
    label: String,
    steps: Vec<PillarStepData>,
    #[props(default)] override_preview: Option<(&'static str, &'static str)>,
    #[props(default)] on_step_click: EventHandler<()>,
) -> Element {
    let _ = label;
    let mut selected = use_signal(|| 0usize);
    let active_idx = selected().min(steps.len().saturating_sub(1));
    let active_step = &steps[active_idx];
    let (shot_src, shot_alt) = override_preview.unwrap_or((
        active_step.screenshot.as_str(),
        active_step.screenshot_alt.as_str(),
    ));

    let stage_tone = match index.as_str() {
        "01" => "media-stage media-stage-workspace",
        "02" => "media-stage media-stage-agents",
        _ => "media-stage media-stage-tools",
    };

    rsx! {
        div { class: "animate-panel-reveal",
            div { class: "{stage_tone}",
                div { class: "media-window",
                    ExpandableImage {
                        src: shot_src.to_string(),
                        alt: shot_alt.to_string(),
                        class: "media-blur-reveal block h-full w-full object-cover".to_string(),
                    }
                }
            }
            ol { class: "mt-4 flex list-none flex-col border-l border-border",
                for (step_idx, step) in steps.iter().enumerate() {
                    li {
                        button {
                            r#type: "button",
                            aria_pressed: if step_idx == active_idx { "true" } else { "false" },
                            class: if step_idx == active_idx {
                                "-ml-px flex w-full cursor-pointer items-baseline gap-4 border-l-2 border-text py-2.5 pl-4 pr-2 text-left transition-colors duration-150 focus:outline-none focus-visible:rounded-r-lg focus-visible:bg-surface/80"
                            } else {
                                "-ml-px flex w-full cursor-pointer items-baseline gap-4 border-l-2 border-transparent py-2.5 pl-4 pr-2 text-left transition-colors duration-150 hover:border-border-strong focus:outline-none focus-visible:rounded-r-lg focus-visible:bg-surface/80"
                            },
                            onclick: move |_| {
                                selected.set(step_idx);
                                on_step_click.call(());
                            },
                            span {
                                class: if step_idx == active_idx {
                                    "shrink-0 font-mono text-xs font-medium text-text"
                                } else {
                                    "shrink-0 font-mono text-xs text-text-faint"
                                },
                                "0{step_idx + 1}"
                            }
                            div {
                                p {
                                    class: if step_idx == active_idx {
                                        "text-sm font-medium text-text"
                                    } else {
                                        "text-sm font-medium text-text-muted"
                                    },
                                    "{step.head}"
                                }
                                div {
                                    class: if step_idx == active_idx {
                                        "grid grid-rows-[1fr] opacity-100 transition-[grid-template-rows,opacity] duration-300 ease-out"
                                    } else {
                                        "grid grid-rows-[0fr] opacity-0 transition-[grid-template-rows,opacity] duration-300 ease-out"
                                    },
                                    div { class: "overflow-hidden",
                                        p { class: "pt-1 text-xs leading-relaxed text-text-muted", "{step.detail}" }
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
fn AcpAgentLogos(
    selected_agent: Option<&'static str>,
    on_select_agent: EventHandler<&'static str>,
) -> Element {
    rsx! {
        div { class: "mt-6 flex flex-wrap items-center gap-2",
            for (name, icon) in ACP_AGENTS {
                {
                    let icon_cls = if icon.ends_with("-color.svg") {
                        "h-4 w-4 shrink-0 rounded-[3px] object-contain"
                    } else {
                        "agent-icon-mono h-4 w-4 shrink-0 rounded-[3px] object-contain"
                    };
                    if agent_showcase_preview(name).is_some() {
                        rsx! {
                            button {
                                r#type: "button",
                                aria_pressed: if selected_agent == Some(*name) { "true" } else { "false" },
                                class: if selected_agent == Some(*name) {
                                    "action-spring inline-flex cursor-pointer items-center gap-2 rounded-full border border-text bg-text/[0.08] px-3 py-1.5 text-xs font-medium text-text backdrop-blur-sm focus:outline-none focus-visible:ring-1 focus-visible:ring-text/50"
                                } else {
                                    "action-spring inline-flex cursor-pointer items-center gap-2 rounded-full border border-border-strong/70 bg-surface/75 px-3 py-1.5 text-xs font-medium text-text backdrop-blur-sm hover:-translate-y-0.5 hover:border-link/50 hover:bg-surface focus:outline-none focus-visible:ring-1 focus-visible:ring-text/50"
                                },
                                onclick: move |event| {
                                    event.stop_propagation();
                                    on_select_agent.call(name);
                                },
                                img {
                                    src: "/agents/{icon}",
                                    alt: "{name} logo",
                                    width: "16",
                                    height: "16",
                                    class: "{icon_cls}",
                                }
                                "{name}"
                            }
                        }
                    } else {
                        rsx! {
                            a {
                                href: "{crate::i18n::localize_href(\"/features#agents\")}",
                                class: "action-spring inline-flex items-center gap-2 rounded-full border border-border-strong/70 bg-surface/75 px-3 py-1.5 text-xs font-medium text-text no-underline backdrop-blur-sm hover:-translate-y-0.5 hover:border-link/50 hover:bg-surface",
                                img {
                                    src: "/agents/{icon}",
                                    alt: "{name} logo",
                                    width: "16",
                                    height: "16",
                                    class: "{icon_cls}",
                                }
                                "{name}"
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn UseCases() -> Element {
    rsx! {
        section { class: "border-b border-border",
            div { class: "mx-auto flex max-w-6xl flex-col gap-6 px-6 py-16 sm:flex-row sm:items-center sm:justify-between sm:py-20",
                div { class: "max-w-xl",
                    p { class: "font-mono text-xs uppercase tracking-[0.14em] text-text-faint",
                        "{t(\"usecases-banner-kicker\")}"
                    }
                    h2 { class: "mt-2 text-2xl font-semibold tracking-tight text-text sm:text-3xl",
                        "{t(\"usecases-banner-title\")}"
                    }
                    p { class: "mt-2 text-sm leading-relaxed text-text-muted",
                        "{t(\"usecases-banner-body\")}"
                    }
                }
                Link {
                    class: "vmux-primary-action action-spring group inline-flex shrink-0 items-center gap-2 self-start rounded-full px-5 py-2.5 text-sm font-medium no-underline hover:-translate-y-0.5 active:translate-y-0 active:scale-[0.97] sm:self-auto",
                    to: Route::use_cases(crate::i18n::current_locale()),
                    "{t(\"usecases-banner-cta\")}"
                    span { class: "inline-block transition-transform duration-200 group-hover:translate-x-1", "→" }
                }
            }
        }
    }
}

#[component]
fn FrameworkSection() -> Element {
    let cli_html = markdown::highlight_code("sh", CLI_SNIPPET);

    rsx! {
        section {
            div { class: "mx-auto grid max-w-6xl gap-10 px-6 py-16 lg:grid-cols-2 lg:items-center sm:py-24",
                div {
                    "data-parallax": "-0.025",
                    class: "parallax-layer",
                    p { class: "font-mono text-[11px] uppercase tracking-[0.14em] text-text-faint",
                        "{t(\"framework-kicker\")}"
                    }
                    h2 { class: "mt-2 text-2xl font-semibold tracking-tight text-text sm:text-3xl",
                        "{t(\"framework-title\")}"
                    }
                    p { class: "mt-3 text-sm leading-relaxed text-text-muted sm:text-base",
                        "{t(\"landing-fw-body\")}"
                    }
                    div { class: "mt-6 flex flex-wrap items-center gap-4 text-sm",
                        Link {
                            class: "action-spring rounded-full border border-border-strong bg-surface/60 px-4 py-2 font-medium text-text no-underline hover:-translate-y-0.5 hover:border-text-muted hover:bg-surface active:translate-y-0 active:scale-[0.97]",
                            to: Route::framework(crate::i18n::current_locale()),
                            "{t(\"framework-cta\")}"
                        }
                        a {
                            class: "action-spring group inline-flex items-center gap-1.5 px-2 py-2 text-link no-underline hover:text-link-hover active:scale-[0.98]",
                            href: "{crate::i18n::localize_href(\"/framework#quickstart\")}",
                            "{t(\"framework-quickstart\")}"
                            span { class: "inline-block transition-transform duration-200 group-hover:translate-x-1", "→" }
                        }
                    }
                }
                div {
                    "data-scroll-scale": "true",
                    class: "scroll-scale-card code-surface group group/try relative overflow-hidden rounded-xl border transition-colors duration-200 hover:shadow-[0_14px_38px_rgba(0,0,0,0.28)]",
                    div { class: "flex items-center justify-between gap-3 border-b border-white/10 bg-white/[0.03] px-4 py-2 font-mono text-xs text-[#9ca3af]",
                        div { class: "flex items-center gap-3",
                            span { "terminal" }
                            span { class: "text-white/25", "·" }
                            span { "vmux_cli" }
                        }
                        div { class: "flex items-center gap-2",
                            CopyButton {
                                text: CLI_SNIPPET.to_string(),
                                toast_message: t("toast-cli-copied").to_string(),
                                dark_surface: true,
                            }
                            TryInVmuxButton {
                                url: run_prompt_deep_link("Scaffold a new Vmux SDK app with `vmux new my_app` and run `vmux serve`"),
                            }
                        }
                    }
                    div { class: "relative",
                        pre { class: "overflow-x-auto p-4",
                            code {
                                class: "font-mono text-xs leading-relaxed sm:text-sm",
                                dangerous_inner_html: "{cli_html}",
                            }
                        }
                    }
                }
            }
        }
    }
}
