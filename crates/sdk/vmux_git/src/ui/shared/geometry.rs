use std::collections::{HashMap, HashSet};

#[cfg(test)]
use vmux_ui::components::virtual_list::{VirtualIndex, VirtualScrollOffset};
use vmux_ui::components::virtual_list::{VirtualLayout, VirtualRange};

use crate::event::GitDiffRow;

use super::layout::DiffLayout;
use super::layout_update::DiffFingerprint;

pub(super) const DIFF_LINE_HEIGHT: f64 = 20.0;
pub(super) const DIFF_HUNK_ACTIONS_HEIGHT: f64 = 36.0;
pub(super) const DIFF_GAP_HEIGHT: f64 = 34.0;
pub(super) const DIFF_FILE_HEADER_HEIGHT: f64 = 36.0;
pub(super) const DIFF_SECTION_GAP: f64 = 12.0;
pub(super) const DIFF_PLACEHOLDER_BODY_HEIGHT: f64 = 144.0;
pub(super) const DIFF_OVERSCAN: usize = 24;

#[derive(Clone, PartialEq)]
pub(super) enum DiffFlatItem {
    SectionGap {
        section_index: usize,
    },
    FileHeader {
        section_index: usize,
        file_path: String,
        fingerprint: Option<DiffFingerprint>,
        placeholder: bool,
        collapsed: bool,
    },
    PlaceholderBody {
        section_index: usize,
        file_path: String,
    },
    Line {
        section_index: usize,
        file_path: Option<String>,
        line_index: u32,
        hunk_control: bool,
    },
    Gap {
        section_index: usize,
        file_path: Option<String>,
        start: u32,
        end: u32,
    },
}

#[derive(Clone, PartialEq)]
pub(super) struct DiffVirtualModel {
    pub(super) items: Vec<DiffFlatItem>,
    pub(super) measured_heights: Vec<Option<f64>>,
    pub(super) sticky_indices: Vec<usize>,
    pub(super) file_headers: HashMap<String, usize>,
    pub(super) virtual_layout: VirtualLayout,
}

impl Default for DiffVirtualModel {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            measured_heights: Vec::new(),
            sticky_indices: Vec::new(),
            file_headers: HashMap::new(),
            virtual_layout: VirtualLayout::from((0, DIFF_LINE_HEIGHT, DIFF_OVERSCAN)),
        }
    }
}

impl From<(&DiffLayout, &str, &HashSet<String>)> for DiffVirtualModel {
    fn from((layout, identity, collapsed): (&DiffLayout, &str, &HashSet<String>)) -> Self {
        let mut items = Vec::new();
        let mut measured_heights = Vec::new();
        let mut sticky_indices = Vec::new();
        let mut file_headers = HashMap::new();

        for (section_index, section) in layout.sections.iter().enumerate() {
            let is_collapsed = section
                .file_path
                .as_ref()
                .is_some_and(|path| collapsed.contains(&format!("{identity}\0{path}")));
            if let Some(file_path) = section.file_path.as_ref() {
                if section_index > 0 {
                    items.push(DiffFlatItem::SectionGap { section_index });
                    measured_heights.push(Some(DIFF_SECTION_GAP));
                }
                let header_index = items.len();
                sticky_indices.push(header_index);
                file_headers.insert(file_path.clone(), header_index);
                items.push(DiffFlatItem::FileHeader {
                    section_index,
                    file_path: file_path.clone(),
                    fingerprint: section.fingerprint,
                    placeholder: section.placeholder,
                    collapsed: is_collapsed,
                });
                measured_heights.push(Some(DIFF_FILE_HEADER_HEIGHT));
                if section.placeholder {
                    items.push(DiffFlatItem::PlaceholderBody {
                        section_index,
                        file_path: file_path.clone(),
                    });
                    measured_heights.push(Some(DIFF_PLACEHOLDER_BODY_HEIGHT));
                    continue;
                }
                if is_collapsed {
                    continue;
                }
            }
            for (row_pos, &row) in section.rows.iter().enumerate() {
                let height = section
                    .row_offsets
                    .get(row_pos + 1)
                    .zip(section.row_offsets.get(row_pos))
                    .map(|(end, start)| end - start)
                    .unwrap_or(DIFF_LINE_HEIGHT);
                match row {
                    GitDiffRow::Line(line_index) => {
                        let hunk_control = height > DIFF_LINE_HEIGHT + 1.0;
                        items.push(DiffFlatItem::Line {
                            section_index,
                            file_path: section.file_path.clone(),
                            line_index,
                            hunk_control,
                        });
                    }
                    GitDiffRow::Gap { start, end, .. } => {
                        items.push(DiffFlatItem::Gap {
                            section_index,
                            file_path: section.file_path.clone(),
                            start,
                            end,
                        });
                    }
                }
                measured_heights.push(Some(height));
            }
        }

        let virtual_layout = VirtualLayout::from((
            items.len(),
            DIFF_LINE_HEIGHT,
            DIFF_OVERSCAN,
            measured_heights.clone(),
        ));
        Self {
            items,
            measured_heights,
            sticky_indices,
            file_headers,
            virtual_layout,
        }
    }
}

#[cfg(test)]
impl DiffVirtualModel {
    pub(super) fn total_height(&self) -> f64 {
        f64::from(&self.virtual_layout)
    }

    pub(super) fn file_offset(&self, path: &str) -> Option<f64> {
        let index = self.file_headers.get(path).copied()?;
        Some(VirtualScrollOffset::from((&self.virtual_layout, index)).0)
    }

    pub(super) fn file_at_offset(&self, offset: f64) -> Option<String> {
        if self.items.is_empty() {
            return None;
        }
        let index = VirtualIndex::from((&self.virtual_layout, offset))
            .0
            .min(self.items.len().saturating_sub(1));
        for item in self.items[..=index].iter().rev() {
            let path = match item {
                DiffFlatItem::SectionGap { .. } => None,
                DiffFlatItem::FileHeader { file_path, .. }
                | DiffFlatItem::PlaceholderBody { file_path, .. } => Some(file_path.as_str()),
                DiffFlatItem::Line { file_path, .. } | DiffFlatItem::Gap { file_path, .. } => {
                    file_path.as_deref()
                }
            };
            if let Some(path) = path {
                return Some(path.to_string());
            }
        }
        None
    }

    pub(super) fn prioritized_placeholder_at(
        &self,
        scroll_top: f64,
        viewport_height: f64,
    ) -> Option<String> {
        let viewport_only_layout = VirtualLayout::from((
            self.items.len(),
            DIFF_LINE_HEIGHT,
            0,
            self.measured_heights.clone(),
        ));
        let viewport_only =
            VirtualRange::from((&viewport_only_layout, scroll_top, viewport_height));
        let overscan = VirtualRange::from((&self.virtual_layout, scroll_top, viewport_height));
        for (start, end) in [
            (viewport_only.start, viewport_only.end),
            (overscan.start, overscan.end),
        ] {
            let end = end.min(self.items.len());
            let start = start.min(end);
            for item in &self.items[start..end] {
                match item {
                    DiffFlatItem::FileHeader {
                        file_path,
                        placeholder: true,
                        ..
                    }
                    | DiffFlatItem::PlaceholderBody { file_path, .. } => {
                        return Some(file_path.clone());
                    }
                    _ => {}
                }
            }
        }
        None
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct ScrollAnchor {
    pub(super) path: String,
    pub(super) row_offset: usize,
    pub(super) lead_rows: usize,
    pub(super) tail_rows: usize,
}

impl TryFrom<(&DiffVirtualModel, VirtualRange)> for ScrollAnchor {
    type Error = ();

    fn try_from((model, range): (&DiffVirtualModel, VirtualRange)) -> Result<Self, Self::Error> {
        let count = model.items.len();
        if count == 0 || range.start >= range.end {
            return Err(());
        }
        let core_start = if range.start == 0 {
            0
        } else {
            range
                .start
                .saturating_add(DIFF_OVERSCAN)
                .min(range.end.saturating_sub(1))
        };
        let core_end = if range.end >= count {
            count
        } else {
            range
                .end
                .saturating_sub(DIFF_OVERSCAN)
                .max(core_start.saturating_add(1))
                .min(count)
        };
        if core_start >= core_end || core_start == 0 {
            return Err(());
        }
        let clamped = core_start.min(count.saturating_sub(1));
        let mut path = None;
        for item in model.items[..=clamped].iter().rev() {
            let candidate = match item {
                DiffFlatItem::SectionGap { .. } => None,
                DiffFlatItem::FileHeader { file_path, .. }
                | DiffFlatItem::PlaceholderBody { file_path, .. } => Some(file_path.as_str()),
                DiffFlatItem::Line { file_path, .. } | DiffFlatItem::Gap { file_path, .. } => {
                    file_path.as_deref()
                }
            };
            if let Some(found) = candidate {
                path = Some(found.to_string());
                break;
            }
        }
        let path = path.ok_or(())?;
        let header_index = model.file_headers.get(&path).copied().ok_or(())?;
        Ok(Self {
            path,
            row_offset: core_start.saturating_sub(header_index),
            lead_rows: core_start.saturating_sub(range.start).min(DIFF_OVERSCAN),
            tail_rows: range.end.saturating_sub(core_start).min(64),
        })
    }
}

#[derive(Default)]
pub(super) struct DiffVirtualModelCache {
    pub(super) layout_version: u64,
    pub(super) identity: String,
    pub(super) collapsed: HashSet<String>,
    pub(super) model: DiffVirtualModel,
    pub(super) version: u64,
}
