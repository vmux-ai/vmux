#![allow(non_snake_case)]

use std::cell::{Cell, RefCell};

use dioxus::prelude::*;
use vmux_api::annotation::{
    AnnotationAnchor, AnnotationDiffSide, AnnotationItem, AnnotationStatus, AnnotationUiState,
};
use vmux_ui::animation::Height;
use vmux_ui::hooks::use_ui_state;

use crate::event::{DiffLine, GitDiffRow, GitDiffViewport};
use crate::review::{ReviewRemoteComment, ReviewUiState};

use super::DiffViewState;
use super::diff_comments::{DiffInlineDraftComposer, DiffRowAnnotations, DiffRowRemoteComments};
use super::geometry::{DIFF_GAP_HEIGHT, DIFF_HUNK_ACTIONS_HEIGHT, DIFF_LINE_HEIGHT, DiffFlatItem};
use super::section::{DiffGap, DiffLineRow, DiffPlaceholderLines};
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
            let viewed = fingerprint
                .is_some_and(|fp| state.viewed_files.read().0.get(&collapse_key) == Some(&fp));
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
                    on_viewed_change: move |checked| {
                        let _ = bool::from(Height(&viewed_height));
                        let mut viewed_files = viewed_state.viewed_files;
                        let mut collapsed_files = viewed_state.collapsed_files;
                        let mut viewed = viewed_files.write();
                        let mut collapsed = collapsed_files.write();
                        if checked {
                            if let Some(fp) = fingerprint {
                                viewed.0.insert(viewed_key.clone(), fp);
                            }
                            collapsed.insert(viewed_key.clone());
                        } else {
                            viewed.0.remove(&viewed_key);
                            collapsed.remove(&viewed_key);
                        }
                        if let Some(handler) = onviewedchange {
                            let count = viewed_state
                                .layout_cache
                                .borrow()
                                .layout
                                .sections
                                .iter()
                                .filter(|section| !section.placeholder)
                                .filter_map(|section| section.file_path.as_deref())
                                .filter(|path| {
                                    viewed
                                        .0
                                        .contains_key(&format!("{viewed_identity}\0{path}"))
                                })
                                .count();
                            handler.call(count);
                        }
                    },
                    on_toggle_collapse: move |_| {
                        let _ = bool::from(Height(&height_element));
                        let mut collapsed_files = collapse_state.collapsed_files;
                        let mut files = collapsed_files.write();
                        if !files.remove(&collapse_key) {
                            files.insert(collapse_key.clone());
                        }
                    },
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
            let hunk = line.hunk.filter(|&hunk| {
                show_hunk_actions && rows.get(index + 1).and_then(|next| next.hunk) != Some(hunk)
            });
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
    let review_state = use_ui_state::<ReviewUiState>().state;
    let row_remote: Vec<ReviewRemoteComment> = review_state
        .read()
        .remote_comments
        .iter()
        .filter(|comment| {
            DiffAnnotationPath(&comment.path) == *effective_file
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
                    && DiffAnnotationPath(file_path) == *effective_file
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
                && DiffAnnotationPath(file_path) == *effective_file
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
    pub(super) next: Cell<Option<DiffNextRequestKey>>,
    pub(super) seek: RefCell<Option<(DiffNextRequestKey, String)>>,
}

pub(super) struct DiffRowHeight(pub(super) GitDiffRow, pub(super) bool);

impl From<DiffRowHeight> for f64 {
    fn from(height: DiffRowHeight) -> Self {
        match height.0 {
            GitDiffRow::Line(_) => {
                DIFF_LINE_HEIGHT
                    + if height.1 {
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

impl PartialEq<str> for DiffAnnotationPath<'_> {
    fn eq(&self, diff_path: &str) -> bool {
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
        assert!(DiffAnnotationPath("") != *"src/main.rs");
        assert!(DiffAnnotationPath("src/main.rs") != *"");
        assert!(DiffAnnotationPath("src/router.rs") == *"src/router.rs");
        assert!(DiffAnnotationPath("src/router.rs") == *"/repo/src/router.rs");
        assert!(DiffAnnotationPath("/repo/src/router.rs") == *"src/router.rs");
        assert!(DiffAnnotationPath("router.rs") != *"src/api_router.rs");
        assert!(DiffAnnotationPath("src/api_router.rs") != *"router.rs");
    }
}
