#![allow(non_snake_case)]

use dioxus::prelude::*;
use vmux_ui::components::avatar::IdentityOrb;
use vmux_ui::components::segmented_control::{SegmentedControl, SegmentedControlItem};
use vmux_ui::i18n::translate;
use vmux_ui::icon::{LineIcon, LineIconView};

use super::super::callbacks::Callbacks;
use crate::event::{BranchEntry, TagEntry};
use crate::state::BranchCollection;

#[component]
pub(super) fn BranchCollectionTabs(
    branch_collection: BranchCollection,
    onselect: EventHandler<BranchCollection>,
) -> Element {
    let active = match branch_collection {
        BranchCollection::Local => "local",
        BranchCollection::Remote => "remote",
        BranchCollection::Tags => "tags",
    };
    let items = vec![
        SegmentedControlItem {
            id: "local".into(),
            label: translate("git-local"),
            icon: None,
        },
        SegmentedControlItem {
            id: "remote".into(),
            label: translate("git-remote"),
            icon: None,
        },
        SegmentedControlItem {
            id: "tags".into(),
            label: translate("git-tags"),
            icon: None,
        },
    ];
    rsx! {
        SegmentedControl {
            active: active.to_string(),
            items,
            onselect: move |id: String| {
                let collection = match id.as_str() {
                    "remote" => BranchCollection::Remote,
                    "tags" => BranchCollection::Tags,
                    _ => BranchCollection::Local,
                };
                onselect.call(collection);
            },
        }
    }
}

#[component]
pub(super) fn BranchRow(
    branch: BranchEntry,
    index: usize,
    remote: bool,
    selected_branch: String,
    #[props(default)] checked_out: bool,
    onselected: EventHandler<()>,
) -> Element {
    let callbacks = try_use_context::<Callbacks>().unwrap_or_default();
    let name = branch.name.clone();
    let title = if !branch.checkout.is_empty() {
        branch.checkout.clone()
    } else if !branch.upstream.is_empty() {
        branch.upstream.clone()
    } else if remote {
        translate("git-remote")
    } else {
        translate("git-local")
    };
    rsx! {
        button {
            id: "git-branch-row-{index}",
            r#type: "button",
            title,
            class: if selected_branch == branch.name {
                "flex h-9 w-full items-center justify-start gap-2 rounded-md bg-primary/[0.10] px-2.5 text-left text-foreground"
            } else {
                "flex h-9 w-full items-center justify-start gap-2 rounded-md px-2.5 text-left text-foreground hover:bg-foreground/[0.045]"
            },
            onclick: move |_| {
                callbacks.on_branch_select.call(name.clone());
                onselected.call(());
            },
            IdentityOrb {
                seed: branch.name.clone(),
                alt: branch.name.clone(),
                class: "size-5".to_string(),
            }
            div { class: "flex min-w-0 flex-1 items-center gap-1.5",
                span { class: "min-w-0 flex-1 truncate text-xs font-medium", "{branch.name}" }
                if branch.ahead > 0 {
                    span { class: "shrink-0 rounded-full bg-git-ahead/10 px-1.5 font-mono text-[8px] text-git-ahead", "↑{branch.ahead}" }
                }
                if branch.behind > 0 {
                    span { class: "shrink-0 rounded-full bg-git-behind/10 px-1.5 font-mono text-[8px] text-git-behind", "↓{branch.behind}" }
                }
                if branch.changed_files > 0 {
                    span {
                        class: "flex shrink-0 items-center gap-1 font-mono text-[8px] tabular-nums text-muted-foreground",
                        title: translate("git-branch-changes"),
                        LineIconView { icon: LineIcon::File, class: "size-2.5" }
                        span { class: "text-foreground/80", "{branch.changed_files}" }
                        span { class: "text-success", "+{branch.insertions}" }
                        span { class: "text-destructive", "−{branch.deletions}" }
                    }
                }
                if checked_out {
                    span { title: translate("common-current"),
                        LineIconView {
                            icon: LineIcon::Check,
                            class: "size-3.5 shrink-0 text-success",
                        }
                    }
                } else if !branch.upstream.is_empty() {
                    span { class: "max-w-[42%] shrink truncate font-mono text-[8px] text-muted-foreground", "{branch.upstream}" }
                }
            }
        }
    }
}

#[component]
pub(super) fn TagRow(
    tag: TagEntry,
    index: usize,
    selected_branch: String,
    onselected: EventHandler<()>,
) -> Element {
    let callbacks = try_use_context::<Callbacks>().unwrap_or_default();
    let name = tag.name.clone();
    rsx! {
        button {
            id: "git-branch-row-{index}",
            r#type: "button",
            title: "{tag.message}",
            class: if selected_branch == tag.name {
                "flex h-9 w-full items-center justify-start gap-2 rounded-md bg-primary/[0.10] px-2.5 text-left text-foreground"
            } else {
                "flex h-9 w-full items-center justify-start gap-2 rounded-md px-2.5 text-left text-foreground hover:bg-foreground/[0.045]"
            },
            onclick: move |_| {
                callbacks.on_branch_select.call(name.clone());
                onselected.call(());
            },
            LineIconView { icon: LineIcon::Tag, class: "size-3 shrink-0 text-git-tag/75" }
            span { class: "min-w-0 flex-1 truncate text-xs font-medium", "{tag.name}" }
            code { class: "shrink-0 font-mono text-[8px] text-muted-foreground", "{tag.short_sha}" }
            span { class: "shrink-0 text-[8px] text-muted-foreground", "{tag.date}" }
        }
    }
}
