#![allow(non_snake_case)]

use dioxus::prelude::*;
use vmux_api::annotation::{AnnotationAnchor, AnnotationDiffSide, AnnotationDraftOpenRequest};
use vmux_ui::components::button::{Button, ButtonVariant};
use vmux_ui::components::skeleton::Skeleton;
use vmux_ui::diff::DiffTone;
use vmux_ui::hooks::send;
use vmux_ui::i18n::{TranslationValue, translate, translate_with};
use vmux_ui::icon::{LineIcon, LineIconView};

use super::super::callbacks::DiffCallbacks;
use crate::event::{DiffKind, DiffLine, DiffRevealRequest};

#[component]
pub(super) fn DiffLineRow(
    line: DiffLine,
    gutter_width: usize,
    hunk: Option<u32>,
    repo_root: ReadSignal<String>,
    path: ReadSignal<String>,
    section_file_path: Option<String>,
    path_bytes: Vec<u8>,
) -> Element {
    let (sign, row_class, text_class, gutter_class) = match line.kind {
        DiffKind::Add => (
            DiffTone::Added.as_ref(),
            "bg-git-added hover:bg-git-added-hover",
            "text-git-added-foreground",
            "bg-git-added-gutter",
        ),
        DiffKind::Remove => (
            DiffTone::Deleted.as_ref(),
            "bg-git-removed hover:bg-git-removed-hover",
            "text-git-removed-foreground",
            "bg-git-removed-gutter",
        ),
        DiffKind::Staged => (
            DiffTone::Staged.as_ref(),
            "bg-git-staged hover:bg-git-staged-hover",
            "text-git-staged-foreground",
            "bg-git-staged-gutter",
        ),
        DiffKind::Hunk => (
            " ",
            "bg-git-hunk",
            "text-git-hunk-foreground",
            "bg-git-hunk-gutter",
        ),
        DiffKind::Context => (
            " ",
            "hover:bg-foreground/[0.025]",
            "text-muted-foreground",
            "bg-foreground/[0.025]",
        ),
    };
    let old_no = line.old_no.map(|v| v.to_string()).unwrap_or_default();
    let new_no = line.new_no.map(|v| v.to_string()).unwrap_or_default();
    let annotate_target = if line.kind != DiffKind::Hunk {
        if let Some(new_no) = line.new_no {
            Some((AnnotationDiffSide::Right, new_no))
        } else {
            line.old_no.map(|old_no| (AnnotationDiffSide::Left, old_no))
        }
    } else {
        None
    };
    let code_excerpt: String = line
        .spans
        .iter()
        .map(|s| s.text.as_str())
        .collect::<String>()
        .trim()
        .chars()
        .take(180)
        .collect();
    rsx! {
        div {
            div { class: "group flex min-w-max whitespace-pre transition-colors {row_class}",
                span { class: "flex shrink-0 select-none {gutter_class}",
                    span {
                        class: "flex shrink-0 items-center justify-end px-2 text-right tabular-nums text-muted-foreground/45 group-hover:text-muted-foreground/75",
                        style: "width:calc(var(--cw, 1ch) * {gutter_width} + 1rem);",
                        "{old_no}"
                    }
                    span {
                        class: "flex shrink-0 items-center justify-end px-2 text-right tabular-nums text-muted-foreground/55 group-hover:text-muted-foreground/85",
                        style: "width:calc(var(--cw, 1ch) * {gutter_width} + 1rem);",
                        "{new_no}"
                    }
                    if let Some((side, line_no)) = annotate_target {
                        span { class: "relative flex w-6 shrink-0 items-center justify-center font-semibold {text_class}",
                            span { class: "group-hover:opacity-0", "{sign}" }
                            button {
                                r#type: "button",
                                title: translate("annotate-pick-page"),
                                aria_label: translate("annotate-pick-page"),
                                class: "absolute inset-0 flex cursor-pointer items-center justify-center rounded bg-primary/15 text-primary opacity-0 transition-opacity group-hover:opacity-100 hover:bg-primary/25",
                                onclick: move |_| {
                                    let file_path = section_file_path
                                        .clone()
                                        .filter(|s| !s.is_empty())
                                        .unwrap_or_else(|| path.read().clone());
                                    let _ = send(&AnnotationDraftOpenRequest {
                                        anchor: AnnotationAnchor::DiffLine {
                                            repo_root: repo_root(),
                                            file_path,
                                            side,
                                            start_line: line_no,
                                            end_line: line_no,
                                            hunk_header: String::new(),
                                            code_excerpt: code_excerpt.clone(),
                                        },
                                    });
                                },
                                LineIconView { icon: LineIcon::Plus, class: "size-3" }
                            }
                        }
                    } else {
                        span {
                            class: "flex w-6 shrink-0 items-center justify-center font-semibold {text_class}",
                            "{sign}"
                        }
                    }
                }
                if line.kind == DiffKind::Hunk {
                    span { class: "min-w-0 px-2 pr-8 font-medium {text_class}",
                        for (j, styled) in line.spans.iter().enumerate() {
                            span { key: "{j}", "{styled.text}" }
                        }
                    }
                } else {
                    span { class: "min-w-0 px-2 pr-8",
                        for (j, styled) in line.spans.iter().enumerate() {
                            {
                                let [lr, lg, lb] = styled.light_fg;
                                let [dr, dg, db] = styled.dark_fg;
                                let mut span_style = format!(
                                    "--syntax-light:rgb({lr},{lg},{lb});--syntax-dark:rgb({dr},{dg},{db});"
                                );
                                if styled.bold {
                                    span_style.push_str("font-weight:700;");
                                }
                                if styled.italic {
                                    span_style.push_str("font-style:italic;");
                                }
                                rsx! {
                                    span { key: "{j}", class: "syntax-token", style: "{span_style}", "{styled.text}" }
                                }
                            }
                        }
                    }
                }
            }
            if let Some(h) = hunk {
                DiffHunkActions {
                    hunk: h,
                    repo_root,
                    path,
                    path_bytes,
                }
            }
        }
    }
}

#[component]
fn DiffHunkActions(
    hunk: u32,
    repo_root: ReadSignal<String>,
    path: ReadSignal<String>,
    path_bytes: Vec<u8>,
) -> Element {
    let callbacks = try_use_context::<DiffCallbacks>().unwrap_or_default();
    let accept_path_bytes = path_bytes.clone();
    let reject_path_bytes = path_bytes;
    rsx! {
        div {
            class: "flex min-w-full items-center justify-end gap-1.5 bg-card/45 px-3 py-1.5 font-sans text-[11px] select-none",
            Button {
                variant: ButtonVariant::Ghost,
                class: "h-6 gap-1 rounded-md bg-success/15 px-2 text-[11px] text-success hover:bg-success/25 hover:text-success",
                onclick: move |_| {
                    callbacks.on_hunk.call((
                        repo_root(),
                        path(),
                        accept_path_bytes.clone(),
                        hunk,
                        true,
                    ));
                },
                LineIconView { icon: LineIcon::Plus, class: "h-3 w-3" }
                {translate("git-stage")}
            }
            Button {
                variant: ButtonVariant::Ghost,
                class: "h-6 gap-1 rounded-md border border-foreground/[0.16] bg-transparent px-2 text-[11px] text-muted-foreground hover:border-destructive/35 hover:bg-transparent hover:text-destructive",
                onclick: move |_| {
                    callbacks.on_hunk.call((
                        repo_root(),
                        path(),
                        reject_path_bytes.clone(),
                        hunk,
                        false,
                    ));
                },
                LineIconView { icon: LineIcon::RotateCcw, class: "h-3 w-3" }
                {translate("git-revert")}
            }
        }
    }
}

#[component]
pub(super) fn DiffPlaceholderLines() -> Element {
    rsx! {
        div { class: "flex flex-col gap-1.5 rounded-b-lg bg-foreground/[0.035] px-3 py-3",
            for width in ["w-3/5", "w-[54%]", "w-[57%]", "w-3/4"] {
                Skeleton { class: "h-2.5 {width} rounded-sm bg-foreground/[0.055]" }
            }
        }
    }
}

pub(super) struct DiffGapRange {
    pub(super) start: u32,
    pub(super) end: u32,
    pub(super) total: u32,
}

impl From<DiffGapRange> for (Option<(u32, u32)>, Option<(u32, u32)>) {
    fn from(range: DiffGapRange) -> Self {
        let hidden = range.end.saturating_sub(range.start);
        let chunk = hidden.min(DiffRevealRequest::CHUNK);
        let previous =
            (hidden > chunk && range.end < range.total).then(|| (range.end - chunk, range.end));
        let next = (hidden > chunk && range.start > 0).then(|| (range.start, range.start + chunk));
        (previous, next)
    }
}

#[component]
pub(super) fn DiffGap(
    generation: u64,
    revision: u64,
    start: u32,
    end: u32,
    total: u32,
    gutter_width: usize,
) -> Element {
    let callbacks = try_use_context::<DiffCallbacks>().unwrap_or_default();
    let range = DiffGapRange { start, end, total };
    let hidden = end.saturating_sub(start);
    let chunk = hidden.min(DiffRevealRequest::CHUNK);
    let (previous, next) = <(Option<(u32, u32)>, Option<(u32, u32)>)>::from(range);
    let show_all = translate_with(
        "git-show-unchanged-lines",
        &[("count", TranslationValue::Number(hidden as i64))],
    );
    rsx! {
        div { class: "flex h-[34px] min-w-full items-stretch bg-git-hunk text-git-hunk-foreground",
            div {
                class: "flex shrink-0 flex-col bg-git-hunk-gutter",
                style: "width:calc(var(--cw, 1ch) * {gutter_width} * 2 + 3.5rem);",
                if let Some((start, end)) = next {
                    DiffGapButton {
                        generation, revision, start, end,
                        icon: LineIcon::ArrowDown,
                        label: translate_with(
                            "git-show-next-lines",
                            &[("count", TranslationValue::Number(chunk as i64))],
                        ),
                    }
                }
                if let Some((start, end)) = previous {
                    DiffGapButton {
                        generation, revision, start, end,
                        icon: LineIcon::ArrowUp,
                        label: translate_with(
                            "git-show-previous-lines",
                            &[("count", TranslationValue::Number(chunk as i64))],
                        ),
                    }
                }
                if previous.is_none() && next.is_none() {
                    DiffGapButton { generation, revision, start, end, icon: LineIcon::ChevronsUpDown, label: show_all.clone() }
                }
            }
            button {
                r#type: "button",
                class: "flex min-w-0 flex-1 items-center gap-2 bg-transparent px-2 text-left font-mono text-[11px] text-git-hunk-foreground outline-none transition-colors hover:bg-git-hunk-gutter/30 focus-visible:bg-git-hunk-gutter/40",
                aria_label: show_all.clone(),
                title: show_all.clone(),
                onclick: move |_| {
                    callbacks.on_reveal.call((generation, revision, start, end));
                },
                span { class: "shrink-0 opacity-70", "⋯" }
                span { "{show_all}" }
            }
        }
    }
}

#[component]
fn DiffGapButton(
    generation: u64,
    revision: u64,
    start: u32,
    end: u32,
    icon: LineIcon,
    label: String,
) -> Element {
    let callbacks = try_use_context::<DiffCallbacks>().unwrap_or_default();
    rsx! {
        button {
            r#type: "button",
            class: "flex min-h-0 w-full flex-1 flex-col items-center justify-center bg-transparent text-git-hunk-foreground outline-none transition-colors hover:bg-git-hunk-foreground/15 focus-visible:bg-git-hunk-foreground/20",
            aria_label: label.clone(),
            title: label,
            onclick: move |_| {
                callbacks.on_reveal.call((generation, revision, start, end));
            },
            if icon == LineIcon::ArrowDown {
                span { class: "h-1 text-[8px] leading-none", "⋯" }
            }
            LineIconView { icon, class: "size-2.5 shrink-0" }
            if icon == LineIcon::ArrowUp {
                span { class: "h-1 text-[8px] leading-none", "⋯" }
            }
        }
    }
}
