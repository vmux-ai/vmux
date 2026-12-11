use dioxus::prelude::*;
use vmux_api::BuiltinIcon;
use vmux_ui::components::avatar::IdentityOrb;
use vmux_ui::components::badge::Badge;
use vmux_ui::components::breadcrumb::{
    BreadcrumbOption, BreadcrumbOptionIcon, BreadcrumbSelector, BreadcrumbSeparator, Breadcrumbs,
};
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::icon::{LineIcon, LineIconView};

#[derive(Clone, PartialEq, Eq)]
struct TrailState {
    space: String,
    surface: String,
    page: String,
}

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

fn resolved_route(trail: &TrailState) -> String {
    match trail.surface.as_str() {
        "Code" => format!("file:///workspace/{}", trail.page),
        "Git" => format!("vmux://git/?branch={}", trail.page),
        "Tasks" => format!("vmux://tasks/?cycle={}", trail.page.replace(' ', "-")),
        _ => format!("vmux://knowledge/projects/{}", trail.page),
    }
}

#[component]
pub fn LiveFeatureComponent(name: String, active_step: usize) -> Element {
    match name.as_str() {
        "header-breadcrumb" => rsx! { HeaderBreadcrumbPreview { active_step } },
        _ => rsx! {},
    }
}

fn push_trail(mut history: Signal<Vec<TrailState>>, mut cursor: Signal<usize>, next: TrailState) {
    let idx = cursor();
    let mut list = history.write();
    list.truncate(idx + 1);
    list.push(next);
    cursor.set(list.len() - 1);
}

#[component]
fn HeaderBreadcrumbPreview(active_step: usize) -> Element {
    let history = use_signal(|| {
        vec![TrailState {
            space: "Product Release".into(),
            surface: "Knowledge".into(),
            page: "workspace-checklist.md".into(),
        }]
    });
    let mut cursor = use_signal(|| 0usize);
    let mut bookmarked = use_signal(|| false);
    let mut pinned = use_signal(|| true);

    let current = history.read().get(cursor()).cloned().unwrap_or(TrailState {
        space: "Product Release".into(),
        surface: "Knowledge".into(),
        page: "workspace-checklist.md".into(),
    });

    let can_back = cursor() > 0;
    let can_forward = cursor() + 1 < history.read().len();
    let spaces = space_options();
    let surfaces = surface_options();
    let pages = page_options(&current.surface);
    let current_space_opt = spaces
        .iter()
        .find(|o| o.value == current.space)
        .cloned()
        .unwrap_or_else(|| spaces[0].clone());
    let current_surface_opt = surfaces
        .iter()
        .find(|o| o.value == current.surface)
        .cloned()
        .unwrap_or_else(|| surfaces[0].clone());
    let route = resolved_route(&current);
    let highlight_controls = active_step == 1;

    rsx! {
        div { class: "relative flex min-h-[19rem] flex-col justify-between rounded-xl border border-border bg-card/95 p-5 shadow-lg",
            div { class: "flex items-center justify-between gap-2 pb-3",
                div { class: "flex items-center gap-1.5",
                    span { class: "h-2.5 w-2.5 rounded-full bg-border-strong" }
                    span { class: "h-2.5 w-2.5 rounded-full bg-border-strong" }
                    span { class: "h-2.5 w-2.5 rounded-full bg-border-strong" }
                }
                Badge { "vmux_ui::components::breadcrumb" }
            }

            div { class: "my-auto space-y-4",
                div {
                    class: "flex flex-wrap items-center justify-between gap-2 rounded-xl border border-border bg-background/95 px-2.5 py-2 shadow-sm",
                    div { class: "flex min-w-0 flex-1 items-center gap-1",
                        div {
                            class: if highlight_controls {
                                "flex items-center gap-0.5 rounded-lg ring-1 ring-info/60"
                            } else {
                                "flex items-center gap-0.5"
                            },
                            Button {
                                variant: ButtonVariant::Ghost,
                                size: ButtonSize::Xs,
                                disabled: !can_back,
                                onclick: move |_| {
                                    if cursor() > 0 {
                                        cursor.set(cursor() - 1);
                                    }
                                },
                                LineIconView { icon: LineIcon::ChevronLeft, class: "size-3.5" }
                            }
                            Button {
                                variant: ButtonVariant::Ghost,
                                size: ButtonSize::Xs,
                                disabled: !can_forward,
                                onclick: move |_| {
                                    if cursor() + 1 < history.read().len() {
                                        cursor.set(cursor() + 1);
                                    }
                                },
                                LineIconView { icon: LineIcon::ChevronRight, class: "size-3.5" }
                            }
                        }

                        Breadcrumbs {
                            class: if !highlight_controls {
                                "rounded-lg px-1 ring-1 ring-info/45".to_string()
                            } else {
                                "px-1".to_string()
                            },
                            BreadcrumbSelector {
                                label: current.space.clone(),
                                value: current.space.clone(),
                                options: spaces,
                                leading: rsx! {
                                    BreadcrumbOptionIcon {
                                        option: current_space_opt,
                                        class: "size-4 shrink-0".to_string(),
                                    }
                                },
                                onselect: {
                                    let surface = current.surface.clone();
                                    let page = current.page.clone();
                                    move |space: String| {
                                        push_trail(
                                            history,
                                            cursor,
                                            TrailState {
                                                space,
                                                surface: surface.clone(),
                                                page: page.clone(),
                                            },
                                        );
                                    }
                                },
                            }
                            BreadcrumbSeparator {}
                            BreadcrumbSelector {
                                label: current.surface.clone(),
                                value: current.surface.clone(),
                                options: surfaces,
                                leading: rsx! {
                                    BreadcrumbOptionIcon {
                                        option: current_surface_opt,
                                        class: "size-3.5 shrink-0".to_string(),
                                    }
                                },
                                onselect: {
                                    let space = current.space.clone();
                                    move |surface: String| {
                                        let next_page = page_options(&surface)
                                            .first()
                                            .map(|o| o.value.clone())
                                            .unwrap_or_default();
                                        push_trail(
                                            history,
                                            cursor,
                                            TrailState {
                                                space: space.clone(),
                                                surface,
                                                page: next_page,
                                            },
                                        );
                                    }
                                },
                            }
                            BreadcrumbSeparator {}
                            BreadcrumbSelector {
                                label: current.page.clone(),
                                value: current.page.clone(),
                                active: true,
                                options: pages,
                                onselect: {
                                    let space = current.space.clone();
                                    let surface = current.surface.clone();
                                    move |page: String| {
                                        push_trail(
                                            history,
                                            cursor,
                                            TrailState {
                                                space: space.clone(),
                                                surface: surface.clone(),
                                                page,
                                            },
                                        );
                                    }
                                },
                            }
                        }
                    }

                    div {
                        class: if highlight_controls {
                            "flex shrink-0 items-center gap-1 rounded-lg px-1 ring-1 ring-info/60"
                        } else {
                            "flex shrink-0 items-center gap-1"
                        },
                        Button {
                            variant: if bookmarked() { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
                            size: ButtonSize::Xs,
                            onclick: move |_| bookmarked.set(!bookmarked()),
                            if bookmarked() { "Saved" } else { "Bookmark" }
                        }
                        Button {
                            variant: if pinned() { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
                            size: ButtonSize::Xs,
                            onclick: move |_| pinned.set(!pinned()),
                            if pinned() { "Pinned" } else { "Pin" }
                        }
                        span { class: "inline-flex items-center gap-1.5 rounded-full border border-border bg-secondary/70 px-2 py-0.5 text-[11px] font-medium text-foreground",
                            IdentityOrb {
                                seed: "gregor".to_string(),
                                alt: "Gregor".to_string(),
                                class: "size-3.5".to_string(),
                            }
                            "Gregor"
                        }
                    }
                }

                div { class: "flex flex-wrap items-center justify-between gap-2 rounded-lg border border-border/70 bg-background/50 px-3 py-2 font-mono text-[11px] text-muted-foreground",
                    span { class: "truncate", "{route}" }
                    div { class: "flex items-center gap-1.5",
                        Badge { "{cursor() + 1} / {history.read().len()}" }
                        if bookmarked() {
                            Badge { "Bookmarked" }
                        }
                        if pinned() {
                            Badge { "Pinned" }
                        }
                    }
                }
            }

            p { class: "pt-3 text-[11px] text-muted-foreground",
                "Hover or click any breadcrumb segment above to navigate Spaces, surfaces, and pages live."
            }
        }
    }
}
