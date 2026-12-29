use crate::cn::cn;
use crate::components::virtual_list::{VirtualList, VirtualListRow};
use crate::diff::DiffTone;
use crate::i18n::translate;
use crate::icon::{LineIcon, LineIconView};
use dioxus::prelude::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DiffLineKind {
    #[default]
    Context,
    Added,
    Deleted,
    HunkHeader,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DiffViewMode {
    #[default]
    Unified,
    Split,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffLine {
    pub kind: DiffLineKind,
    pub old_line: Option<usize>,
    pub new_line: Option<usize>,
    pub content: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffSplitRow {
    pub left: Option<DiffLine>,
    pub right: Option<DiffLine>,
}

#[component]
pub fn DiffViewer(
    lines: Vec<DiffLine>,
    #[props(default)] mode: DiffViewMode,
    #[props(default)] on_mode_change: Option<EventHandler<DiffViewMode>>,
    #[props(default)] title: String,
    #[props(default)] collapsed: bool,
    #[props(default)] on_toggle_collapse: Option<EventHandler<()>>,
    #[props(default)] hide_header: bool,
    #[props(default = 24.0)] row_height: f64,
    #[props(default = 320.0)] viewport_height: f64,
    #[props(default = 6)] overscan: usize,
    #[props(default)] class: String,
) -> Element {
    let added_count = lines
        .iter()
        .filter(|line| line.kind == DiffLineKind::Added)
        .count();
    let deleted_count = lines
        .iter()
        .filter(|line| line.kind == DiffLineKind::Deleted)
        .count();
    let split_rows = if mode == DiffViewMode::Split {
        let mut rows = Vec::new();
        let mut index = 0usize;
        while index < lines.len() {
            let line = &lines[index];
            match line.kind {
                DiffLineKind::Context | DiffLineKind::HunkHeader => {
                    rows.push(DiffSplitRow {
                        left: Some(line.clone()),
                        right: Some(line.clone()),
                    });
                    index += 1;
                }
                DiffLineKind::Deleted => {
                    let mut deleted = Vec::new();
                    while index < lines.len() && lines[index].kind == DiffLineKind::Deleted {
                        deleted.push(lines[index].clone());
                        index += 1;
                    }
                    let mut added = Vec::new();
                    while index < lines.len() && lines[index].kind == DiffLineKind::Added {
                        added.push(lines[index].clone());
                        index += 1;
                    }
                    let count = deleted.len().max(added.len());
                    for offset in 0..count {
                        rows.push(DiffSplitRow {
                            left: deleted.get(offset).cloned(),
                            right: added.get(offset).cloned(),
                        });
                    }
                }
                DiffLineKind::Added => {
                    rows.push(DiffSplitRow {
                        left: None,
                        right: Some(line.clone()),
                    });
                    index += 1;
                }
            }
        }
        rows
    } else {
        Vec::new()
    };
    let item_count = if mode == DiffViewMode::Split {
        split_rows.len()
    } else {
        lines.len()
    };
    let toggle_label = if collapsed {
        translate("common-expand")
    } else {
        translate("common-collapse")
    };

    let header = (!hide_header).then(|| {
        rsx! {
            div { class: "flex items-center justify-between border-b border-border-subtle bg-card/95 px-3 py-1.5 text-ui-xs backdrop-blur-xs",
                div { class: "flex min-w-0 items-center gap-2",
                    if let Some(toggle_handler) = on_toggle_collapse {
                        button {
                            r#type: "button",
                            aria_expanded: if collapsed { "false" } else { "true" },
                            aria_label: "{toggle_label}",
                            "data-vmux-diff-collapse-toggle": "",
                            class: "flex size-5 shrink-0 cursor-pointer items-center justify-center rounded text-muted-foreground transition-colors hover:bg-surface-hover hover:text-foreground",
                            onclick: move |_| toggle_handler.call(()),
                            LineIconView {
                                icon: if collapsed { LineIcon::ChevronRight } else { LineIcon::ChevronDown },
                                class: "size-3.5".to_string(),
                            }
                        }
                    }
                    if !title.is_empty() {
                        span { class: "truncate font-mono font-medium text-foreground", "{title}" }
                    }
                    span { class: "font-mono text-success", "+{added_count}" }
                    span { class: "font-mono text-destructive", "-{deleted_count}" }
                }
                if let Some(handler) = on_mode_change {
                    div { class: "inline-flex items-center gap-1 rounded-md bg-surface-subtle p-0.5",
                        button {
                            r#type: "button",
                            class: if mode == DiffViewMode::Unified {
                                "cursor-pointer rounded bg-card px-2 py-0.5 text-[11px] font-medium text-foreground"
                            } else {
                                "cursor-pointer rounded px-2 py-0.5 text-[11px] text-muted-foreground hover:text-foreground"
                            },
                            onclick: move |_| handler.call(DiffViewMode::Unified),
                            {translate("diff-viewer-unified")}
                        }
                        button {
                            r#type: "button",
                            class: if mode == DiffViewMode::Split {
                                "cursor-pointer rounded bg-card px-2 py-0.5 text-[11px] font-medium text-foreground"
                            } else {
                                "cursor-pointer rounded px-2 py-0.5 text-[11px] text-muted-foreground hover:text-foreground"
                            },
                            onclick: move |_| handler.call(DiffViewMode::Split),
                            {translate("diff-viewer-split")}
                        }
                    }
                }
            }
        }
    });

    if collapsed {
        return rsx! {
            div {
                "data-vmux-diff-viewer": "",
                "data-vmux-diff-mode": if mode == DiffViewMode::Split { "split" } else { "unified" },
                "data-collapsed": "true",
                class: cn(["overflow-hidden rounded-lg bg-card font-mono ring-1 ring-border-subtle", class.as_str()]),
                if let Some(header_el) = header {
                    {header_el}
                }
            }
        };
    }

    let empty = rsx! {
        div { class: "flex items-center justify-center px-4 py-10 text-ui-xs text-muted-foreground",
            {translate("diff-viewer-empty")}
        }
    };

    rsx! {
        div {
            "data-vmux-diff-viewer": "",
            "data-vmux-diff-mode": if mode == DiffViewMode::Split { "split" } else { "unified" },
            "data-collapsed": "false",
            class: cn(["overflow-hidden rounded-lg bg-card font-mono ring-1 ring-border-subtle", class.as_str()]),
            VirtualList {
                item_count,
                item_height: row_height,
                viewport_height,
                overscan,
                header,
                empty: Some(empty),
                render_row: move |vrow: VirtualListRow| {
                    if mode == DiffViewMode::Split {
                        let Some(pair) = split_rows.get(vrow.index) else {
                            return rsx! {};
                        };
                        return rsx! {
                            div {
                                "data-vmux-diff-split-row": "{vrow.index}",
                                style: "height: {vrow.height}px;",
                                class: "grid grid-cols-2 divide-x divide-border-subtle text-[11px]",
                                DiffSideCell { line: pair.left.clone(), show_new: false }
                                DiffSideCell { line: pair.right.clone(), show_new: true }
                            }
                        };
                    }
                    let Some(line) = lines.get(vrow.index) else {
                        return rsx! {};
                    };
                    let (row_class, sign_class, sign, kind_attr) = match line.kind {
                        DiffLineKind::Added => (
                            DiffTone::Added.row_class(),
                            DiffTone::Added.text_class(),
                            DiffTone::Added.sign(),
                            "added",
                        ),
                        DiffLineKind::Deleted => (
                            DiffTone::Deleted.row_class(),
                            DiffTone::Deleted.text_class(),
                            DiffTone::Deleted.sign(),
                            "deleted",
                        ),
                        DiffLineKind::HunkHeader => (
                            "bg-primary-subtle text-primary",
                            "text-primary",
                            "@",
                            "hunk",
                        ),
                        DiffLineKind::Context => ("", "text-muted-foreground/40", " ", "context"),
                    };
                    let old_num = line.old_line.map_or_else(String::new, |n| n.to_string());
                    let new_num = line.new_line.map_or_else(String::new, |n| n.to_string());
                    rsx! {
                        div {
                            "data-vmux-diff-line-kind": kind_attr,
                            style: "height: {vrow.height}px;",
                            class: cn(["flex items-center gap-2 px-3 text-[11px] leading-none", row_class]),
                            span { class: "w-9 shrink-0 text-right text-muted-foreground/55 select-none", "{old_num}" }
                            span { class: "w-9 shrink-0 text-right text-muted-foreground/55 select-none", "{new_num}" }
                            span { class: cn(["w-3 shrink-0 select-none font-semibold", sign_class]), "{sign}" }
                            span { class: "min-w-0 flex-1 truncate whitespace-pre text-foreground", "{line.content}" }
                        }
                    }
                },
            }
        }
    }
}

#[component]
fn DiffSideCell(line: Option<DiffLine>, show_new: bool) -> Element {
    let Some(line) = line else {
        return rsx! { div { class: "bg-surface-subtle" } };
    };
    let (row_class, sign_class, sign) = match line.kind {
        DiffLineKind::Added => (
            DiffTone::Added.row_class(),
            DiffTone::Added.text_class(),
            DiffTone::Added.sign(),
        ),
        DiffLineKind::Deleted => (
            DiffTone::Deleted.row_class(),
            DiffTone::Deleted.text_class(),
            DiffTone::Deleted.sign(),
        ),
        DiffLineKind::HunkHeader => ("bg-primary-subtle text-primary", "text-primary", "@"),
        DiffLineKind::Context => ("", "text-muted-foreground/40", " "),
    };
    let num = if show_new {
        line.new_line
    } else {
        line.old_line
    }
    .map_or_else(String::new, |n| n.to_string());
    rsx! {
        div { class: cn(["flex min-w-0 items-center gap-2 px-2 leading-none", row_class]),
            span { class: "w-8 shrink-0 text-right text-muted-foreground/55 select-none", "{num}" }
            span { class: cn(["w-3 shrink-0 select-none font-semibold", sign_class]), "{sign}" }
            span { class: "min-w-0 flex-1 truncate whitespace-pre text-foreground", "{line.content}" }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::core::VirtualDom;

    #[component]
    fn SplitPairingFixture() -> Element {
        let lines = vec![
            DiffLine {
                kind: DiffLineKind::Context,
                old_line: Some(1),
                new_line: Some(1),
                content: "fn main() {".into(),
            },
            DiffLine {
                kind: DiffLineKind::Deleted,
                old_line: Some(2),
                new_line: None,
                content: "    old_call();".into(),
            },
            DiffLine {
                kind: DiffLineKind::Added,
                old_line: None,
                new_line: Some(2),
                content: "    new_call();".into(),
            },
            DiffLine {
                kind: DiffLineKind::Added,
                old_line: None,
                new_line: Some(3),
                content: "    extra();".into(),
            },
        ];
        rsx! {
            DiffViewer {
                lines,
                mode: DiffViewMode::Split,
            }
        }
    }

    #[test]
    fn split_pairing_aligns_adjacent_deletions_and_additions() {
        let mut dom = VirtualDom::new(SplitPairingFixture);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert_eq!(
            html.matches("data-vmux-diff-split-row=\"").count(),
            3,
            "{html}"
        );
        assert!(html.contains("fn main() {"), "{html}");
        assert!(html.contains("    old_call();"), "{html}");
        assert!(html.contains("    new_call();"), "{html}");
        assert!(html.contains("    extra();"), "{html}");
    }
}
