#![allow(non_snake_case)]

use std::cell::{Cell, RefCell};

use dioxus::prelude::*;
use vmux_api::annotation::{
    AnnotationAnchor, AnnotationDiffSide, AnnotationItem, AnnotationStatus, AnnotationUiState,
};
use vmux_ui::hooks::{send, use_ui_state};

use crate::event::{DiffLine, GitDiffNextRequest, GitDiffRow, GitDiffSeekRequest, GitDiffViewport};
use crate::review::{GitReviewRemoteComment, GitReviewUiState};

use super::diff_comments::{DiffInlineDraftComposer, DiffRowAnnotations, DiffRowRemoteComments};

use super::geometry::DiffGeometry;
use super::layout::DiffLayout;
use super::layout_update::DiffFingerprint;
use super::section::{
    DiffGap, DiffLineRow, DiffPlaceholderLines, DiffPresentation, DiffVirtualRows,
};

#[component]
pub(super) fn DiffSectionBody(
    section: VisibleDiffSection,
    placeholder: bool,
    collapsed: bool,
    rows: Vec<DiffLine>,
    repo_root: ReadSignal<String>,
    path: ReadSignal<String>,
    path_bytes: Vec<u8>,
    generation: u64,
    revision: u64,
    total_rows: u32,
    gutter_width: usize,
) -> Element {
    let show_hunk_actions = !path().is_empty();
    let section_file_path = section.file_path.clone();
    let effective_file = section_file_path
        .clone()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| path.read().clone());
    let active_repo = repo_root.read();
    let normalized_repo = active_repo.trim_end_matches('/');
    let ann_state = use_ui_state::<AnnotationUiState>().state;
    let ann_snapshot = ann_state.read().clone();
    let review_state = use_ui_state::<GitReviewUiState>().state;
    let remote_comments: Vec<GitReviewRemoteComment> = review_state
        .read()
        .remote_comments
        .iter()
        .filter(|comment| DiffAnnotationPath(&comment.path).matches(&effective_file))
        .cloned()
        .collect();
    let active_draft = ann_snapshot.draft.filter(|draft| {
        matches!(
            &draft.anchor,
            AnnotationAnchor::DiffLine {
                repo_root: ann_repo,
                file_path,
                ..
            } if (normalized_repo.is_empty()
                    || ann_repo.is_empty()
                    || ann_repo.trim_end_matches('/') == normalized_repo)
                && DiffAnnotationPath(file_path).matches(&effective_file)
        )
    });
    let file_annotations: Vec<AnnotationItem> = ann_snapshot
        .items
        .into_iter()
        .filter(|item| item.status != AnnotationStatus::Resolved)
        .filter(|item| {
            matches!(
                &item.anchor,
                AnnotationAnchor::DiffLine {
                    repo_root: ann_repo,
                    file_path,
                    ..
                } if (normalized_repo.is_empty()
                        || ann_repo.is_empty()
                        || ann_repo.trim_end_matches('/') == normalized_repo)
                    && DiffAnnotationPath(file_path).matches(&effective_file)
            )
        })
        .collect();
    rsx! {
        div { "data-vmux-height-body": "",
            if placeholder {
                DiffPlaceholderLines {}
            } else if !collapsed {
                if section.top_spacer > 0.0 {
                    DiffVirtualRows { height: section.top_spacer }
                }
                for display_row in section.rows {
                    match display_row {
                        GitDiffRow::Line(index) => {
                            let index = index as usize;
                            let line = &rows[index];
                            let hunk = DiffPresentation::hunk_end(&rows, index)
                                .filter(|_| show_hunk_actions);
                            let row_notes: Vec<AnnotationItem> = file_annotations
                                .iter()
                                .filter(|item| matches!(
                                    &item.anchor,
                                    AnnotationAnchor::DiffLine { side, start_line, end_line, .. }
                                        if match side {
                                            AnnotationDiffSide::Right => line.new_no.is_some_and(|n| n >= *start_line && n <= *end_line),
                                            AnnotationDiffSide::Left => line.old_no.is_some_and(|n| n >= *start_line && n <= *end_line),
                                        }
                                ))
                                .cloned()
                                .collect();
                            let row_remote: Vec<GitReviewRemoteComment> = remote_comments
                                .iter()
                                .filter(|comment| {
                                    if comment.side.eq_ignore_ascii_case("LEFT") {
                                        line.old_no == Some(comment.line)
                                    } else {
                                        line.new_no == Some(comment.line)
                                    }
                                })
                                .cloned()
                                .collect();
                            let row_draft = active_draft.as_ref().filter(|draft| {
                                matches!(
                                    &draft.anchor,
                                    AnnotationAnchor::DiffLine { side, start_line, .. }
                                        if match side {
                                            AnnotationDiffSide::Right => line.new_no == Some(*start_line),
                                            AnnotationDiffSide::Left => line.old_no == Some(*start_line),
                                        }
                                )
                            }).cloned();
                            rsx! {
                                DiffLineRow {
                                    key: "line-{index}-{line.kind:?}-{line.old_no:?}-{line.new_no:?}",
                                    line: line.clone(),
                                    gutter_width,
                                    hunk,
                                    repo_root,
                                    path,
                                    section_file_path: section_file_path.clone(),
                                    path_bytes: path_bytes.clone(),
                                }
                                if !row_remote.is_empty() {
                                    DiffRowRemoteComments {
                                        comments: row_remote,
                                        repo_root: active_repo.clone(),
                                    }
                                }
                                if !row_notes.is_empty() {
                                    DiffRowAnnotations { notes: row_notes }
                                }
                                if let Some(draft) = row_draft {
                                    DiffInlineDraftComposer { draft }
                                }
                            }
                        }
                        GitDiffRow::Gap { start, end, .. } => rsx! {
                            DiffGap {
                                key: "gap-{start}-{end}",
                                generation,
                                revision,
                                start,
                                end,
                                total: total_rows,
                                gutter_width,
                            }
                        },
                    }
                }
                if section.bottom_spacer > 0.0 {
                    DiffVirtualRows { height: section.bottom_spacer }
                }
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct DiffNextRequestKey {
    pub(super) generation: u64,
    pub(super) revision: u64,
}

impl From<&GitDiffViewport> for DiffNextRequestKey {
    fn from(viewport: &GitDiffViewport) -> Self {
        Self {
            generation: viewport.generation,
            revision: viewport.revision,
        }
    }
}

#[derive(Default)]
pub(super) struct DiffNextRequest {
    next: Cell<Option<DiffNextRequestKey>>,
    seek: RefCell<Option<(DiffNextRequestKey, String)>>,
}

impl DiffNextRequest {
    pub(super) fn send_key(&self, key: Option<DiffNextRequestKey>) {
        let Some(key) = key else {
            return;
        };
        if !self.claim(key) {
            return;
        }
        if send(&GitDiffNextRequest {
            generation: key.generation,
            revision: key.revision,
        })
        .is_err()
        {
            self.next.set(None);
        }
    }

    pub(super) fn claim(&self, key: DiffNextRequestKey) -> bool {
        if self.next.get() == Some(key) {
            return false;
        }
        self.next.set(Some(key));
        true
    }

    pub(super) fn send_seek(&self, key: Option<DiffNextRequestKey>, path: String) {
        let Some(key) = key else {
            return;
        };
        let current = (key, path.clone());
        if self.seek.borrow().as_ref() == Some(&current) {
            return;
        }
        self.seek.borrow_mut().replace(current);
        if send(&GitDiffSeekRequest {
            generation: key.generation,
            revision: key.revision,
            path,
        })
        .is_err()
        {
            self.seek.borrow_mut().take();
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) struct DiffRenderWindow {
    pub(super) top: f64,
    pub(super) height: f64,
}

impl DiffRenderWindow {
    pub(super) const LINE_HEIGHT: f64 = 20.0;
    pub(super) const GAP_HEIGHT: f64 = 34.0;
    pub(super) const FILE_HEADER_HEIGHT: f64 = 36.0;
    pub(super) const SECTION_GAP: f64 = 12.0;
    pub(super) const PLACEHOLDER_HEIGHT: f64 = 180.0;
    const OVERSCAN: f64 = 4800.0;
    const GUARD: f64 = 1600.0;
    const STEP: f64 = 640.0;

    pub(super) fn at(top: f64, height: f64) -> Self {
        Self {
            top: (top.max(0.0) / Self::STEP).floor() * Self::STEP,
            height: height.max(3200.0),
        }
    }

    pub(super) fn from_scroll(top: f64, height: f64) -> Self {
        Self::at(top, height)
    }

    pub(super) fn range(self) -> (f64, f64) {
        (
            (self.top - Self::OVERSCAN).max(0.0),
            self.top + self.height + Self::OVERSCAN,
        )
    }

    pub(super) fn covers(self, top: f64, height: f64) -> bool {
        let (start, end) = self.range();
        let guarded_start = if start == 0.0 {
            0.0
        } else {
            start + Self::GUARD
        };
        let guarded_end = (end - Self::GUARD).max(guarded_start);
        top >= guarded_start && top + height <= guarded_end
    }

    pub(super) fn clamped(self, total_height: f64) -> Self {
        Self {
            top: self.top.min((total_height - self.height).max(0.0)),
            height: self.height,
        }
    }
}

impl DiffLayout {
    pub(super) fn placeholder_path(
        &self,
        geometry: &DiffGeometry,
        window: DiffRenderWindow,
    ) -> Option<String> {
        if let Some(path) =
            self.placeholder_between(geometry, window.top, window.top + window.height)
        {
            return Some(path);
        }
        let (range_start, range_end) = window.range();
        self.placeholder_between(geometry, range_start, range_end)
    }

    fn placeholder_between(
        &self,
        geometry: &DiffGeometry,
        range_start: f64,
        range_end: f64,
    ) -> Option<String> {
        let first = geometry
            .ends
            .partition_point(|section_end| *section_end < range_start);
        for (index, section) in self.sections.iter().enumerate().skip(first) {
            if geometry.starts[index] > range_end {
                return None;
            }
            if section.placeholder {
                return section.file_path.clone();
            }
        }
        None
    }
}

pub(super) struct DiffRowHeight(pub(super) GitDiffRow);

impl DiffRowHeight {
    pub(super) fn px(self, hunk_control: bool) -> f64 {
        match self.0 {
            GitDiffRow::Line(_) => {
                DiffRenderWindow::LINE_HEIGHT + if hunk_control { 36.0 } else { 0.0 }
            }
            GitDiffRow::Gap { .. } => DiffRenderWindow::GAP_HEIGHT,
        }
    }
}

pub(super) struct VisibleDiffLayout {
    pub(super) top_spacer: f64,
    pub(super) bottom_spacer: f64,
    pub(super) sections: Vec<VisibleDiffSection>,
}

#[derive(Clone, PartialEq)]
pub(super) struct VisibleDiffSection {
    pub(super) index: usize,
    pub(super) file_path: Option<String>,
    pub(super) fingerprint: Option<DiffFingerprint>,
    pub(super) placeholder: bool,
    pub(super) rows: Vec<GitDiffRow>,
    pub(super) top_spacer: f64,
    pub(super) bottom_spacer: f64,
}

struct DiffAnnotationPath<'a>(&'a str);

impl DiffAnnotationPath<'_> {
    fn matches(self, diff_path: &str) -> bool {
        let ann = self.0.trim_start_matches("./").trim_end_matches('/');
        let diff = diff_path.trim_start_matches("./").trim_end_matches('/');
        if ann.is_empty() || diff.is_empty() {
            return false;
        }
        ann == diff
            || diff
                .strip_suffix(ann)
                .is_some_and(|prefix| prefix.ends_with('/'))
            || ann
                .strip_suffix(diff)
                .is_some_and(|prefix| prefix.ends_with('/'))
    }
}

#[cfg(test)]
mod tests {
    use super::DiffAnnotationPath;

    #[test]
    fn diff_file_path_matching_requires_non_empty_and_segment_boundaries() {
        assert!(!DiffAnnotationPath("").matches("src/main.rs"));
        assert!(!DiffAnnotationPath("src/main.rs").matches(""));
        assert!(DiffAnnotationPath("src/router.rs").matches("src/router.rs"));
        assert!(DiffAnnotationPath("src/router.rs").matches("/repo/src/router.rs"));
        assert!(DiffAnnotationPath("/repo/src/router.rs").matches("src/router.rs"));
        assert!(!DiffAnnotationPath("router.rs").matches("src/api_router.rs"));
        assert!(!DiffAnnotationPath("src/api_router.rs").matches("router.rs"));
    }
}
