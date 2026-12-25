#![allow(non_snake_case)]

use std::cell::{Cell, RefCell};

use dioxus::prelude::*;
use vmux_api::annotation::{
    AnnotationAnchor, AnnotationDiffSide, AnnotationItem, AnnotationStatus, AnnotationUiState,
};
use vmux_ui::hooks::{send, use_ui_state};

use crate::event::{DiffLine, GitDiffNextRequest, GitDiffRow, GitDiffSeekRequest, GitDiffViewport};
use crate::review::{GitReviewRemoteComment, GitReviewUiState};

use super::DiffViewState;
use super::diff_comments::{DiffInlineDraftComposer, DiffRowAnnotations, DiffRowRemoteComments};
use super::geometry::{DIFF_GAP_HEIGHT, DIFF_HUNK_ACTIONS_HEIGHT, DIFF_LINE_HEIGHT, DiffFlatItem};
use super::section::{DiffGap, DiffLineRow, DiffPlaceholderLines, DiffPresentation};
use super::section_header::DiffSectionHeader;

#[component]
pub(super) fn DiffVirtualItemView(
    state: DiffViewState,
    item: DiffFlatItem,
    rows: Vec<DiffLine>,
    identity: String,
    repo_root: ReadSignal<String>,
    path: ReadSignal<String>,
    path_bytes: Vec<u8>,
    generation: u64,
    revision: u64,
    total_rows: u32,
    gutter_width: usize,
    onviewedchange: Option<EventHandler<usize>>,
) -> Element {
    match item {
        DiffFlatItem::SectionGap { .. } => rsx! {
            div { class: "h-3 w-full" }
        },
        DiffFlatItem::FileHeader {
            file_path,
            fingerprint,
            placeholder,
            collapsed,
            ..
        } => {
            let collapse_key = format!("{identity}\0{file_path}");
            let viewed = state
                .viewed_files
                .read()
                .contains(&collapse_key, fingerprint);
            let height_element = format!(
                "git-diff-section-{}",
                crate::DiffAnchor::from(file_path.as_bytes()).0
            );
            let viewed_key = collapse_key.clone();
            let viewed_height = height_element.clone();
            let viewed_identity = identity;
            let viewed_state = state.clone();
            let collapse_state = state;
            rsx! {
                DiffSectionHeader {
                    file_path,
                    repo_root,
                    placeholder,
                    collapsed,
                    viewed,
                    on_viewed_change: move |checked| viewed_state.toggle_viewed(
                        viewed_key.clone(),
                        fingerprint,
                        checked,
                        &viewed_height,
                        &viewed_identity,
                        onviewedchange,
                    ),
                    on_toggle_collapse: move |_| collapse_state.toggle_collapsed(
                        &collapse_key,
                        &height_element,
                    ),
                }
            }
        }
        DiffFlatItem::PlaceholderBody { .. } => rsx! {
            DiffPlaceholderLines {}
        },
        DiffFlatItem::Line {
            file_path,
            line_index,
            ..
        } => {
            let index = line_index as usize;
            let Some(line) = rows.get(index) else {
                return rsx! {};
            };
            let show_hunk_actions = !path().is_empty();
            let hunk = DiffPresentation::hunk_end(&rows, index).filter(|_| show_hunk_actions);
            rsx! {
                DiffAnnotatedLine {
                    line: line.clone(),
                    gutter_width,
                    hunk,
                    repo_root,
                    path,
                    section_file_path: file_path,
                    path_bytes,
                }
            }
        }
        DiffFlatItem::Gap { start, end, .. } => rsx! {
            DiffGap {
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

#[component]
fn DiffAnnotatedLine(
    line: DiffLine,
    gutter_width: usize,
    hunk: Option<u32>,
    repo_root: ReadSignal<String>,
    path: ReadSignal<String>,
    section_file_path: Option<String>,
    path_bytes: Vec<u8>,
) -> Element {
    let effective_file = section_file_path
        .clone()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| path.read().clone());
    let active_repo = repo_root.read().clone();
    let normalized_repo = active_repo.trim_end_matches('/');
    let ann_snapshot = use_ui_state::<AnnotationUiState>().state.read().clone();
    let review_state = use_ui_state::<GitReviewUiState>().state;
    let row_remote: Vec<GitReviewRemoteComment> = review_state
        .read()
        .remote_comments
        .iter()
        .filter(|comment| {
            DiffAnnotationPath(&comment.path).matches(&effective_file)
                && if comment.side.eq_ignore_ascii_case("LEFT") {
                    line.old_no == Some(comment.line)
                } else {
                    line.new_no == Some(comment.line)
                }
        })
        .cloned()
        .collect();
    let row_notes: Vec<AnnotationItem> = ann_snapshot
        .items
        .into_iter()
        .filter(|item| item.status != AnnotationStatus::Resolved)
        .filter(|item| {
            matches!(
                &item.anchor,
                AnnotationAnchor::DiffLine {
                    repo_root: ann_repo,
                    file_path,
                    side,
                    start_line,
                    end_line,
                    ..
                } if (normalized_repo.is_empty()
                        || ann_repo.is_empty()
                        || ann_repo.trim_end_matches('/') == normalized_repo)
                    && DiffAnnotationPath(file_path).matches(&effective_file)
                    && match side {
                        AnnotationDiffSide::Right => line.new_no.is_some_and(|n| n >= *start_line && n <= *end_line),
                        AnnotationDiffSide::Left => line.old_no.is_some_and(|n| n >= *start_line && n <= *end_line),
                    }
            )
        })
        .collect();
    let row_draft = ann_snapshot.draft.filter(|draft| {
        matches!(
            &draft.anchor,
            AnnotationAnchor::DiffLine {
                repo_root: ann_repo,
                file_path,
                side,
                start_line,
                ..
            } if (normalized_repo.is_empty()
                    || ann_repo.is_empty()
                    || ann_repo.trim_end_matches('/') == normalized_repo)
                && DiffAnnotationPath(file_path).matches(&effective_file)
                && match side {
                    AnnotationDiffSide::Right => line.new_no == Some(*start_line),
                    AnnotationDiffSide::Left => line.old_no == Some(*start_line),
                }
        )
    });
    rsx! {
        div { class: "bg-foreground/[0.035]",
            DiffLineRow {
                line,
                gutter_width,
                hunk,
                repo_root,
                path,
                section_file_path,
                path_bytes,
            }
            if !row_remote.is_empty() {
                DiffRowRemoteComments {
                    comments: row_remote,
                    repo_root: active_repo,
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

pub(super) struct DiffRowHeight(pub(super) GitDiffRow);

impl DiffRowHeight {
    pub(super) fn px(self, hunk_control: bool) -> f64 {
        match self.0 {
            GitDiffRow::Line(_) => {
                DIFF_LINE_HEIGHT
                    + if hunk_control {
                        DIFF_HUNK_ACTIONS_HEIGHT
                    } else {
                        0.0
                    }
            }
            GitDiffRow::Gap { .. } => DIFF_GAP_HEIGHT,
        }
    }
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
