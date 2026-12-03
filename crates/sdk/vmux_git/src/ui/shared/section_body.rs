#![allow(non_snake_case)]

use std::cell::{Cell, RefCell};

use dioxus::prelude::*;
use vmux_ui::hooks::send;

use crate::event::{DiffLine, GitDiffNextRequest, GitDiffRow, GitDiffSeekRequest, GitDiffViewport};

use super::DiffViewState;
use super::geometry::DiffGeometry;
use super::layout::DiffLayout;
use super::layout_update::DiffFingerprint;
use super::section::{
    DiffGap, DiffLineRow, DiffPlaceholderLines, DiffPresentation, DiffVirtualRows,
};

impl DiffViewState {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_section_body(
        &self,
        section: VisibleDiffSection,
        placeholder: bool,
        collapsed: bool,
        rows: &[DiffLine],
        repo_root: ReadSignal<String>,
        path: ReadSignal<String>,
        path_bytes: &[u8],
        generation: u64,
        revision: u64,
        total_rows: u32,
        gutter_width: usize,
    ) -> Element {
        let show_hunk_actions = !path().is_empty();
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
                                let hunk = DiffPresentation::hunk_end(rows, index)
                                    .filter(|_| show_hunk_actions);
                                rsx! {
                                    DiffLineRow {
                                        key: "line-{index}-{line.kind:?}-{line.old_no:?}-{line.new_no:?}",
                                        line: line.clone(),
                                        gutter_width,
                                        hunk,
                                        repo_root,
                                        path,
                                        path_bytes: path_bytes.to_vec(),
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

pub(super) struct DiffRowHeight;

impl DiffRowHeight {
    pub(super) fn of(row: GitDiffRow, hunk_control: bool) -> f64 {
        match row {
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

pub(super) struct VisibleDiffSection {
    pub(super) index: usize,
    pub(super) file_path: Option<String>,
    pub(super) fingerprint: Option<DiffFingerprint>,
    pub(super) placeholder: bool,
    pub(super) rows: Vec<GitDiffRow>,
    pub(super) top_spacer: f64,
    pub(super) bottom_spacer: f64,
}
