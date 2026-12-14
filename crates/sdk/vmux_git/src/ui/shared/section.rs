#![allow(non_snake_case)]

use std::collections::HashSet;

use dioxus::prelude::*;
use vmux_api::annotation::{AnnotationAnchor, AnnotationDiffSide, AnnotationDraftOpenRequest};
use vmux_ui::components::button::{Button, ButtonVariant};
use vmux_ui::components::skeleton::Skeleton;
use vmux_ui::diff::DiffTone;
use vmux_ui::hooks::send;
use vmux_ui::i18n::{TranslationValue, translate, translate_with};
use vmux_ui::icon::{LineIcon, LineIconView};

use crate::event::{DiffKind, DiffLine, GitDiffRevealRequest, GitHunkRequest, StyledSpan};

use super::DiffViewState;
use super::layout_update::ViewedFiles;
use super::section_body::{DiffSectionBody, VisibleDiffSection};
use super::section_header::DiffSectionHeader;

pub(super) struct DiffPresentation(DiffKind);

impl From<DiffKind> for DiffPresentation {
    fn from(kind: DiffKind) -> Self {
        Self(kind)
    }
}

impl DiffPresentation {
    fn span_style(span: &StyledSpan) -> String {
        let [lr, lg, lb] = span.light_fg;
        let [dr, dg, db] = span.dark_fg;
        let mut s =
            format!("--syntax-light:rgb({lr},{lg},{lb});--syntax-dark:rgb({dr},{dg},{db});");
        if span.bold {
            s.push_str("font-weight:700;");
        }
        if span.italic {
            s.push_str("font-style:italic;");
        }
        s
    }

    fn opt_no(n: Option<u32>) -> String {
        n.map(|v| v.to_string()).unwrap_or_default()
    }

    pub(super) fn hunk_end(lines: &[DiffLine], index: usize) -> Option<u32> {
        let hunk = lines.get(index)?.hunk?;
        (lines.get(index + 1).and_then(|line| line.hunk) != Some(hunk)).then_some(hunk)
    }

    fn sign(&self) -> &'static str {
        match self.0 {
            DiffKind::Add => DiffTone::Added.sign(),
            DiffKind::Remove => DiffTone::Deleted.sign(),
            DiffKind::Staged => DiffTone::Staged.sign(),
            DiffKind::Context | DiffKind::Hunk => " ",
        }
    }

    fn row_class(&self) -> &'static str {
        match self.0 {
            DiffKind::Add => "bg-git-added hover:bg-git-added-hover",
            DiffKind::Remove => "bg-git-removed hover:bg-git-removed-hover",
            DiffKind::Staged => "bg-git-staged hover:bg-git-staged-hover",
            DiffKind::Hunk => "bg-git-hunk",
            DiffKind::Context => "hover:bg-foreground/[0.025]",
        }
    }

    fn text_class(&self) -> &'static str {
        match self.0 {
            DiffKind::Add => "text-git-added-foreground",
            DiffKind::Remove => "text-git-removed-foreground",
            DiffKind::Staged => "text-git-staged-foreground",
            DiffKind::Hunk => "text-git-hunk-foreground",
            DiffKind::Context => "text-muted-foreground",
        }
    }

    fn gutter_class(&self) -> &'static str {
        match self.0 {
            DiffKind::Add => "bg-git-added-gutter",
            DiffKind::Remove => "bg-git-removed-gutter",
            DiffKind::Staged => "bg-git-staged-gutter",
            DiffKind::Hunk => "bg-git-hunk-gutter",
            DiffKind::Context => "bg-foreground/[0.025]",
        }
    }
}

impl DiffViewState {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_section(
        &self,
        section: VisibleDiffSection,
        identity: &str,
        repo_root: ReadSignal<String>,
        path: ReadSignal<String>,
        path_bytes: &[u8],
        rows: &[DiffLine],
        generation: u64,
        revision: u64,
        total_rows: u32,
        gutter_width: usize,
        collapsed_snapshot: &HashSet<String>,
        viewed_snapshot: &ViewedFiles,
        onviewedchange: Option<EventHandler<usize>>,
    ) -> Element {
        let file_path = section.file_path.clone();
        let placeholder = section.placeholder;
        let collapse_key = file_path
            .as_ref()
            .map(|file_path| format!("{identity}\0{file_path}"));
        let collapsed = collapse_key
            .as_ref()
            .is_some_and(|key| collapsed_snapshot.contains(key));
        let viewed = collapse_key
            .as_ref()
            .is_some_and(|key| viewed_snapshot.contains(key, section.fingerprint));
        let reveal_path = file_path.clone().unwrap_or_default();
        let height_element = format!(
            "git-diff-section-{}",
            crate::GitUrl::file_hash(reveal_path.as_bytes())
        );
        let section_class = if file_path.is_some() && section.index > 0 {
            "mt-3 w-full min-w-0 overflow-clip rounded-lg bg-foreground/[0.035]"
        } else if file_path.is_some() {
            "w-full min-w-0 overflow-clip rounded-lg bg-foreground/[0.035]"
        } else {
            "contents"
        };
        let scroll_anchor_id = if file_path.is_some() {
            height_element.clone()
        } else {
            format!("git-diff-scroll-anchor-{}", section.index)
        };
        let (fingerprint, header_key) = (section.fingerprint, collapse_key.unwrap_or_default());
        let (viewed_key, viewed_height, viewed_identity, collapse_identity) = (
            header_key.clone(),
            height_element.clone(),
            identity.to_string(),
            identity.to_string(),
        );
        let (viewed_reveal, collapse_reveal, viewed_state, collapse_state) = (
            reveal_path.clone(),
            reveal_path.clone(),
            self.clone(),
            self.clone(),
        );
        rsx! {
            section {
                key: "section-{scroll_anchor_id}-{file_path:?}",
                id: scroll_anchor_id,
                class: section_class,
                aria_busy: placeholder,
                style: "overflow-anchor:none;",
                "data-vmux-scroll-anchor": reveal_path,
                if let Some(header_path) = file_path {
                    DiffSectionHeader {
                        file_path: header_path,
                        repo_root,
                        placeholder,
                        collapsed,
                        viewed,
                        on_viewed_change: move |checked| viewed_state.toggle_viewed(viewed_key.clone(), fingerprint, checked, &viewed_height, &viewed_identity, &viewed_reveal, onviewedchange),
                        on_toggle_collapse: move |_| collapse_state.toggle_collapsed(&header_key, &height_element, &collapse_identity, &collapse_reveal),
                    }
                }
                DiffSectionBody {
                    section,
                    placeholder,
                    collapsed,
                    rows: rows.to_vec(),
                    repo_root,
                    path,
                    path_bytes: path_bytes.to_vec(),
                    generation,
                    revision,
                    total_rows,
                    gutter_width,
                }
            }
        }
    }
}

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
    let presentation = DiffPresentation::from(line.kind);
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
            div { class: "group flex min-w-max whitespace-pre transition-colors {presentation.row_class()}",
                span { class: "flex shrink-0 select-none {presentation.gutter_class()}",
                    span {
                        class: "flex shrink-0 items-center justify-end px-2 text-right tabular-nums text-muted-foreground/45 group-hover:text-muted-foreground/75",
                        style: "width:calc(var(--cw, 1ch) * {gutter_width} + 1rem);",
                        "{DiffPresentation::opt_no(line.old_no)}"
                    }
                    span {
                        class: "flex shrink-0 items-center justify-end px-2 text-right tabular-nums text-muted-foreground/55 group-hover:text-muted-foreground/85",
                        style: "width:calc(var(--cw, 1ch) * {gutter_width} + 1rem);",
                        "{DiffPresentation::opt_no(line.new_no)}"
                    }
                    if let Some((side, line_no)) = annotate_target {
                        span { class: "relative flex w-6 shrink-0 items-center justify-center font-semibold {presentation.text_class()}",
                            span { class: "group-hover:opacity-0", "{presentation.sign()}" }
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
                            class: "flex w-6 shrink-0 items-center justify-center font-semibold {presentation.text_class()}",
                            "{presentation.sign()}"
                        }
                    }
                }
                if line.kind == DiffKind::Hunk {
                    span { class: "min-w-0 px-2 pr-8 font-medium {presentation.text_class()}",
                        for (j, styled) in line.spans.iter().enumerate() {
                            span { key: "{j}", "{styled.text}" }
                        }
                    }
                } else {
                    span { class: "min-w-0 px-2 pr-8",
                        for (j, styled) in line.spans.iter().enumerate() {
                            span { key: "{j}", class: "syntax-token", style: "{DiffPresentation::span_style(styled)}", "{styled.text}" }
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
    let accept_path_bytes = path_bytes.clone();
    let reject_path_bytes = path_bytes;
    rsx! {
        div {
            class: "flex min-w-full items-center justify-end gap-1.5 bg-card/45 px-3 py-1.5 font-sans text-[11px] select-none",
            Button {
                variant: ButtonVariant::Ghost,
                class: "h-6 gap-1 rounded-md bg-success/15 px-2 text-[11px] text-success hover:bg-success/25 hover:text-success",
                onclick: move |_| {
                    let _ = send(&GitHunkRequest {
                        repo_root: repo_root(),
                        path: path(),
                        path_bytes: accept_path_bytes.clone(),
                        hunk,
                        accept: true,
                    });
                },
                LineIconView { icon: LineIcon::Plus, class: "h-3 w-3" }
                {translate("git-stage")}
            }
            Button {
                variant: ButtonVariant::Ghost,
                class: "h-6 gap-1 rounded-md border border-foreground/[0.16] bg-transparent px-2 text-[11px] text-muted-foreground hover:border-destructive/35 hover:bg-transparent hover:text-destructive",
                onclick: move |_| {
                    let _ = send(&GitHunkRequest {
                        repo_root: repo_root(),
                        path: path(),
                        path_bytes: reject_path_bytes.clone(),
                        hunk,
                        accept: false,
                    });
                },
                LineIconView { icon: LineIcon::RotateCcw, class: "h-3 w-3" }
                {translate("git-revert")}
            }
        }
    }
}

#[component]
pub(super) fn DiffVirtualSpacer(height: f64) -> Element {
    rsx! {
        div { class: "relative w-full min-w-0", style: "height:{height}px;overflow-anchor:none;",
            div { class: "pointer-events-none sticky top-0", DiffPlaceholderLines {} }
        }
    }
}

#[component]
pub(super) fn DiffLoadingSurface(height: f64) -> Element {
    rsx! {
        div { class: "min-h-full overflow-hidden", style: "height:{height}px;", "data-vmux-loading-surface": "", aria_busy: true,
            DiffPlaceholderLines {}
        }
    }
}

#[component]
pub(super) fn DiffPlaceholderLines() -> Element {
    rsx! {
        div { class: "flex flex-col gap-1.5 px-3 py-3",
            for width in ["w-3/5", "w-[54%]", "w-[57%]", "w-3/4"] {
                Skeleton { class: "h-2.5 {width} rounded-sm bg-foreground/[0.055]" }
            }
        }
    }
}

#[component]
pub(super) fn DiffVirtualRows(height: f64) -> Element {
    rsx! {
        div { class: "pointer-events-none relative w-full", style: "height:{height}px;overflow-anchor:none;",
            div { class: "sticky top-9", DiffPlaceholderLines {} }
        }
    }
}

pub(super) struct DiffGapRange {
    pub(super) start: u32,
    pub(super) end: u32,
    pub(super) total: u32,
}

impl DiffGapRange {
    fn hidden(&self) -> u32 {
        self.end.saturating_sub(self.start)
    }

    fn chunk(&self) -> u32 {
        self.hidden().min(GitDiffRevealRequest::CHUNK)
    }

    pub(super) fn previous(&self) -> Option<(u32, u32)> {
        (self.hidden() > self.chunk() && self.end < self.total)
            .then(|| (self.end - self.chunk(), self.end))
    }

    pub(super) fn next(&self) -> Option<(u32, u32)> {
        (self.hidden() > self.chunk() && self.start > 0)
            .then(|| (self.start, self.start + self.chunk()))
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
    let range = DiffGapRange { start, end, total };
    let hidden = range.hidden();
    let chunk = range.chunk();
    let previous = range.previous();
    let next = range.next();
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
                    let _ = send(&GitDiffRevealRequest { generation, revision, start, end });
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
    rsx! {
        button {
            r#type: "button",
            class: "flex min-h-0 w-full flex-1 flex-col items-center justify-center bg-transparent text-git-hunk-foreground outline-none transition-colors hover:bg-git-hunk-foreground/15 focus-visible:bg-git-hunk-foreground/20",
            aria_label: label.clone(),
            title: label,
            onclick: move |_| {
                let _ = send(&GitDiffRevealRequest { generation, revision, start, end });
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
