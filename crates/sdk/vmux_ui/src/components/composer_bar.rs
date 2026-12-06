use dioxus::prelude::*;

pub use menus::{ComposerChipIcon, ComposerMenus, ComposerMenusProps};
pub use types::{
    AgentMenuData, BranchMenuData, ComposerChip, ComposerChipVisual, ComposerMenuKind,
    EffortMenuData, LiveViewMenuData, ModelMenuData, PermissionMenuData, ProjectMenuData,
};

use crate::cn::cn;
use crate::components::avatar::{AgentThumbnail, IdentityOrb};
use crate::components::skeleton::Skeleton;
use crate::i18n::{TranslationValue, translate, translate_with};

mod menus;
mod types;

const COMPOSER_CHIP: &str = "flex h-7 max-w-44 shrink-0 items-center gap-1 rounded-lg px-1.5 text-[11px] text-muted-foreground";
const COMPOSER_CHIP_LABEL_TIGHT: &str = "@max-[34rem]:hidden";
const COMPOSER_CHIP_INTERACTIVE: &str =
    "transition hover:bg-foreground/[0.08] hover:text-foreground";
const COMPOSER_CHIP_OPEN: &str = "transition bg-foreground/[0.12] text-foreground";
const COMPOSER_CHIP_SKELETON: &str = "h-2.5 rounded bg-muted-foreground/15";

#[derive(Clone, PartialEq, Props)]
pub struct ComposerBarProps {
    pub opened: Option<ComposerMenuKind>,
    #[props(default = true)]
    pub compact: bool,
    #[props(default)]
    pub agent: Option<ComposerChip>,
    #[props(default)]
    pub model: Option<ComposerChip>,
    #[props(default)]
    pub effort: Option<ComposerChip>,
    #[props(default)]
    pub permission: Option<ComposerChip>,
    #[props(default)]
    pub project: Option<ComposerChip>,
    #[props(default)]
    pub branch: Option<ComposerChip>,
    #[props(default)]
    pub live_view: Option<ComposerChip>,
    #[props(default)]
    pub is_git_repo: bool,
    #[props(default)]
    pub workspace_known: bool,
    #[props(default)]
    pub uncommitted: u32,
    #[props(default)]
    pub ahead: u32,
    #[props(default)]
    pub status: String,
    #[props(default)]
    pub active_subagents: usize,
    #[props(default)]
    pub active_tasks: usize,
    #[props(default)]
    pub queued_count: usize,
}

#[component]
pub fn StatusDot(status: String, size_class: String) -> Element {
    let tone = match status.as_str() {
        "streaming" | "interrupted" => "bg-amber-400 shadow-[0_0_8px_rgba(251,191,36,0.65)]",
        "installing" => "bg-sky-400 shadow-[0_0_8px_rgba(56,189,248,0.65)]",
        "awaiting" => "bg-violet-400 shadow-[0_0_8px_rgba(167,139,250,0.65)]",
        "errored" => "bg-red-500 shadow-[0_0_8px_rgba(239,68,68,0.65)]",
        "in_use" => "bg-muted-foreground/60",
        _ => "bg-success shadow-[0_0_8px_rgba(16,185,129,0.65)]",
    };
    rsx! {
        span { class: cn([size_class.as_str(), "rounded-full", tone]) }
    }
}

#[component]
pub fn ComposerStatus(
    #[props(default)] status: String,
    #[props(default)] active_subagents: usize,
    #[props(default)] active_tasks: usize,
    #[props(default)] queued_count: usize,
) -> Element {
    let run_label = match status.as_str() {
        "streaming" => translate("composer-status-running"),
        "awaiting" => translate("composer-status-approval"),
        "installing" => translate("composer-status-starting"),
        "errored" => translate("composer-status-error"),
        "in_use" => translate("sessions-busy-title"),
        _ => String::new(),
    };
    rsx! {
        div { class: "flex shrink-0 items-center gap-1 text-[10px] text-muted-foreground",
            if !run_label.is_empty() {
                span { class: "flex h-7 items-center gap-1.5 rounded-lg px-2",
                    StatusDot { status, size_class: "h-1.5 w-1.5" }
                    "{run_label}"
                }
            }
            if active_subagents > 0 {
                span {
                    class: "flex h-7 items-center gap-1 rounded-lg bg-violet-500/[0.07] px-2 text-violet-600 dark:text-violet-300",
                    title: translate("composer-status-subagents"),
                    svg {
                        class: "h-3.5 w-3.5",
                        view_box: "0 0 24 24",
                        fill: "none",
                        stroke: "currentColor",
                        stroke_width: "1.8",
                        stroke_linecap: "round",
                        stroke_linejoin: "round",
                        circle { cx: "9", cy: "8", r: "3" }
                        path { d: "M3.5 19a5.5 5.5 0 0 1 11 0" }
                        circle { cx: "17", cy: "9", r: "2.5" }
                        path { d: "M15.5 14.5A4.5 4.5 0 0 1 21 19" }
                    }
                    "{active_subagents}"
                }
            }
            if active_tasks > 0 {
                span {
                    class: "flex h-7 items-center gap-1 rounded-lg px-2",
                    title: translate("composer-status-tasks-title"),
                    {translate_with("composer-status-tasks", &[("count", TranslationValue::Number(active_tasks as i64))])}
                }
            }
            if queued_count > 0 {
                span {
                    class: "flex h-7 items-center gap-1 rounded-lg px-2",
                    title: translate("composer-status-queued-title"),
                    {translate_with("composer-status-queued", &[("count", TranslationValue::Number(queued_count as i64))])}
                }
            }
        }
    }
}

#[component]
pub fn WorkspaceBadges(
    is_git_repo: bool,
    workspace_known: bool,
    uncommitted: u32,
    ahead: u32,
) -> Element {
    rsx! {
        if is_git_repo {
            if uncommitted > 0 {
                span {
                    class: "shrink-0 font-mono text-[10px] text-amber-500",
                    title: translate("composer-uncommitted-changes"),
                    "\u{25cf} {uncommitted}"
                }
            }
            if ahead > 0 {
                span {
                    class: "shrink-0 font-mono text-[10px] text-sky-500",
                    title: translate("composer-commits-ahead"),
                    "\u{2191}{ahead}"
                }
            }
        } else if workspace_known {
            span { class: "h-7 shrink-0 content-center rounded-lg px-2 text-[10px] text-muted-foreground/70",
                {translate("composer-no-git")}
            }
        }
    }
}

#[component]
pub fn ComposerBar(props: ComposerBarProps) -> Element {
    let ComposerBarProps {
        opened,
        compact,
        agent,
        model,
        effort,
        permission,
        project,
        branch,
        live_view,
        is_git_repo,
        workspace_known,
        uncommitted,
        ahead,
        status,
        active_subagents,
        active_tasks,
        queued_count,
    } = props;
    rsx! {
        div { class: "@container flex min-w-0 items-center justify-between gap-1",
            div { class: "flex min-w-0 flex-1 items-center gap-1 overflow-x-auto",
                if let Some(chip) = agent {
                    ComposerChipSlot {
                        kind: ComposerMenuKind::Agent,
                        chip, compact,
                        open: opened == Some(ComposerMenuKind::Agent),
                    }
                }
                if let Some(chip) = model {
                    ComposerChipSlot {
                        kind: ComposerMenuKind::Model,
                        chip, compact,
                        open: opened == Some(ComposerMenuKind::Model),
                    }
                }
                if let Some(chip) = effort {
                    ComposerChipSlot {
                        kind: ComposerMenuKind::Effort,
                        chip, compact,
                        open: opened == Some(ComposerMenuKind::Effort),
                    }
                }
                if let Some(chip) = project {
                    ComposerChipSlot { kind: ComposerMenuKind::Project, chip, compact, open: opened == Some(ComposerMenuKind::Project) }
                }
                if let Some(chip) = branch {
                    ComposerChipSlot { kind: ComposerMenuKind::Branch, chip, compact, open: opened == Some(ComposerMenuKind::Branch) }
                }
                WorkspaceBadges {
                    is_git_repo,
                    workspace_known,
                    uncommitted,
                    ahead,
                }
            }
            div { class: "flex shrink-0 items-center gap-1",
                if let Some(chip) = live_view {
                    ComposerChipSlot {
                        kind: ComposerMenuKind::LiveView,
                        chip,
                        open: opened == Some(ComposerMenuKind::LiveView),
                    }
                }
                if let Some(chip) = permission {
                    ComposerChipSlot {
                        kind: ComposerMenuKind::Permission,
                        chip, compact,
                        open: opened == Some(ComposerMenuKind::Permission),
                    }
                }
                ComposerStatus { status, active_subagents, active_tasks, queued_count }
            }
        }
    }
}

#[component]
fn ComposerChipSlot(
    kind: ComposerMenuKind,
    chip: ComposerChip,
    open: bool,
    #[props(default = true)] compact: bool,
) -> Element {
    if chip.loading {
        let width = kind.skeleton_width();
        let label_class = cn([
            COMPOSER_CHIP_SKELETON,
            if compact {
                COMPOSER_CHIP_LABEL_TIGHT
            } else {
                ""
            },
            width,
        ]);
        return rsx! {
            span { class: COMPOSER_CHIP,
                ComposerChipIcon { kind }
                Skeleton { class: label_class }
                svg {
                    class: "h-3 w-3 shrink-0 opacity-50",
                    view_box: "0 0 24 24",
                    fill: "none",
                    stroke: "currentColor",
                    stroke_width: "2",
                    path { d: "m8 10 4 4 4-4" }
                }
            }
        };
    }
    let label_class = kind.label_class();
    let label_class = cn([
        label_class,
        if compact {
            COMPOSER_CHIP_LABEL_TIGHT
        } else {
            ""
        },
    ]);
    let icon = match chip.visual.clone() {
        ComposerChipVisual::Kind => rsx! { ComposerChipIcon { kind } },
        ComposerChipVisual::Agent { icon, seed } => {
            let icon_url = icon.favicon_url().to_string();
            rsx! {
                AgentThumbnail {
                    src: (!icon_url.is_empty()).then_some(icon_url),
                    seed,
                    background: String::new(),
                    alt: chip.label.clone(),
                    class: "h-3.5 w-3.5 text-[5px]",
                }
            }
        }
        ComposerChipVisual::Identity { seed } => rsx! {
            IdentityOrb {
                seed,
                alt: chip.label.clone(),
                class: "h-3.5 w-3.5".to_string(),
            }
        },
    };
    if chip.disabled {
        return rsx! {
            button {
                class: cn([COMPOSER_CHIP, "cursor-not-allowed opacity-50"]),
                disabled: true,
                aria_disabled: true,
                title: "{chip.title}",
                {icon}
                span { class: label_class, "{chip.label}" }
                svg {
                    class: "h-3 w-3 shrink-0 opacity-50",
                    view_box: "0 0 24 24",
                    fill: "none",
                    stroke: "currentColor",
                    stroke_width: "2",
                    path { d: "m8 10 4 4 4-4" }
                }
            }
        };
    }
    let Some(on_open) = chip.on_open else {
        return rsx! {
            span { class: COMPOSER_CHIP, title: "{chip.title}",
                {icon}
                span { class: label_class, "{chip.label}" }
            }
        };
    };
    let state = match open {
        true => COMPOSER_CHIP_OPEN,
        false => COMPOSER_CHIP_INTERACTIVE,
    };
    let chip_class = cn([COMPOSER_CHIP, state]);
    rsx! {
        button {
            class: chip_class,
            title: "{chip.title}",
            aria_label: "{chip.title}",
            r#type: "button",
            onmousedown: move |event| event.prevent_default(),
            onclick: move |_| on_open.call(()),
            {icon}
            span { class: label_class, "{chip.label}" }
            svg {
                class: if open { "h-3 w-3 shrink-0 rotate-180 opacity-70 transition-transform duration-200 ease-out" } else { "h-3 w-3 shrink-0 opacity-50 transition-transform duration-200 ease-out" },
                view_box: "0 0 24 24",
                fill: "none",
                stroke: "currentColor",
                stroke_width: "2",
                path { d: "m8 10 4 4 4-4" }
            }
        }
    }
}
