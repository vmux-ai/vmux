use dioxus::prelude::*;

pub use menus::{ComposerChipIcon, ComposerMenus, ComposerMenusProps};
pub use types::{
    AgentMenuData, BranchMenuData, ComposerChip, ComposerChipVisual, ComposerMenuKind,
    EffortMenuData, LiveViewMenuData, ModelMenuData, PermissionMenuData, ProjectMenuData,
};

use crate::cn::cn;
use crate::components::avatar::{IdentityOrb, ProviderThumbnail};
use crate::components::skeleton::Skeleton;
use crate::i18n::{TranslationValue, translate, translate_with};

mod menus;
mod types;

const COMPOSER_CHIP: &str = "flex h-7 max-w-44 shrink-0 items-center gap-1 rounded-lg px-1.5 text-ui-xs text-muted-foreground";
const COMPOSER_CHIP_LABEL_TIGHT: &str = "@max-[34rem]:hidden";
const COMPOSER_CHIP_INTERACTIVE: &str = "transition hover:bg-surface-hover hover:text-foreground";
const COMPOSER_CHIP_OPEN: &str = "transition bg-surface-active text-foreground";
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
        "streaming" | "interrupted" => "bg-warning",
        "installing" => "bg-sky-400",
        "awaiting" => "bg-foreground/75",
        "errored" => "bg-red-500",
        "in_use" => "bg-muted-foreground/60",
        _ => "bg-success",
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
        div { class: "flex shrink-0 items-center gap-1 text-ui-xxs text-muted-foreground",
            if !run_label.is_empty() {
                span { class: "flex h-7 items-center gap-1.5 rounded-lg px-2",
                    StatusDot { status, size_class: "h-1.5 w-1.5" }
                    "{run_label}"
                }
            }
            if active_subagents > 0 {
                span {
                    class: "flex h-7 items-center gap-1 rounded-lg bg-surface-hover px-2 text-foreground-secondary",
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
                    class: "shrink-0 font-mono text-ui-xxs text-warning",
                    title: translate("composer-uncommitted-changes"),
                    "\u{25cf} {uncommitted}"
                }
            }
            if ahead > 0 {
                span {
                    class: "shrink-0 font-mono text-ui-xxs text-sky-500",
                    title: translate("composer-commits-ahead"),
                    "\u{2191}{ahead}"
                }
            }
        } else if workspace_known {
            span { class: "h-7 shrink-0 content-center rounded-lg px-2 text-ui-xxs text-muted-foreground/70",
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
    let secondary_opacity = if opened.is_some() {
        "opacity-100"
    } else {
        "opacity-65 transition-opacity group-hover/composer-bar:opacity-100 group-focus-within/composer-bar:opacity-100"
    };
    rsx! {
        div { class: "group/composer-bar @container flex min-w-0 items-center justify-between gap-1",
            div { class: "scrollbar-hidden flex min-w-0 flex-1 items-center gap-1 overflow-x-auto",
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
                    div { class: "shrink-0 {secondary_opacity}",
                        ComposerChipSlot {
                            kind: ComposerMenuKind::Effort,
                            chip, compact,
                            open: opened == Some(ComposerMenuKind::Effort),
                        }
                    }
                }
                if let Some(chip) = project {
                    ComposerChipSlot { kind: ComposerMenuKind::Project, chip, compact, open: opened == Some(ComposerMenuKind::Project) }
                }
                if let Some(chip) = branch {
                    div { class: "shrink-0 {secondary_opacity}",
                        ComposerChipSlot { kind: ComposerMenuKind::Branch, chip, compact, open: opened == Some(ComposerMenuKind::Branch) }
                    }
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
                    div { class: "shrink-0 {secondary_opacity}",
                        ComposerChipSlot {
                            kind: ComposerMenuKind::LiveView,
                            chip,
                            open: opened == Some(ComposerMenuKind::LiveView),
                        }
                    }
                }
                if let Some(chip) = permission {
                    div { class: "shrink-0 {secondary_opacity}",
                        ComposerChipSlot {
                            kind: ComposerMenuKind::Permission,
                            chip, compact,
                            open: opened == Some(ComposerMenuKind::Permission),
                        }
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
    let tight = if compact
        && matches!(
            kind,
            ComposerMenuKind::LiveView | ComposerMenuKind::Permission
        ) {
        COMPOSER_CHIP_LABEL_TIGHT
    } else {
        ""
    };
    if chip.loading {
        let width = match kind {
            ComposerMenuKind::Agent
            | ComposerMenuKind::Effort
            | ComposerMenuKind::Branch
            | ComposerMenuKind::LiveView => "w-12",
            ComposerMenuKind::Model | ComposerMenuKind::Permission | ComposerMenuKind::Project => {
                "w-16"
            }
        };
        let label_class = cn([COMPOSER_CHIP_SKELETON, tight, width]);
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
    let base_label_class = match kind {
        ComposerMenuKind::Agent | ComposerMenuKind::Project => {
            "max-w-28 truncate @max-[28rem]:max-w-20"
        }
        ComposerMenuKind::Branch => "max-w-28 truncate font-mono text-ui-xxs @max-[28rem]:max-w-20",
        ComposerMenuKind::Effort | ComposerMenuKind::Permission => "truncate capitalize",
        ComposerMenuKind::Model | ComposerMenuKind::LiveView => "truncate",
    };
    let label_class = cn([base_label_class, tight]);
    let icon = match chip.visual.clone() {
        ComposerChipVisual::Kind => rsx! { ComposerChipIcon { kind } },
        ComposerChipVisual::Agent { icon, seed } => {
            let icon_url = icon.as_ref().to_string();
            rsx! {
                ProviderThumbnail {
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
                class: if open { "h-3 w-3 shrink-0 rotate-180 opacity-70 transition-transform duration-75 ease-out" } else { "h-3 w-3 shrink-0 opacity-50 transition-transform duration-75 ease-out" },
                view_box: "0 0 24 24",
                fill: "none",
                stroke: "currentColor",
                stroke_width: "2",
                path { d: "m8 10 4 4 4-4" }
            }
        }
    }
}
