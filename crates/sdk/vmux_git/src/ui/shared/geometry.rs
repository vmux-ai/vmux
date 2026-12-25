use std::collections::{HashMap, HashSet};

use vmux_ui::components::virtual_list::{VirtualLayout, VirtualRange};

use crate::event::GitDiffRow;

use super::layout::{DiffLayout, DiffLayoutCache};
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

impl DiffFlatItem {
    pub(super) fn file_path(&self) -> Option<&str> {
        match self {
            Self::SectionGap { .. } => None,
            Self::FileHeader { file_path, .. } | Self::PlaceholderBody { file_path, .. } => {
                Some(file_path.as_str())
            }
            Self::Line { file_path, .. } | Self::Gap { file_path, .. } => file_path.as_deref(),
        }
    }

    fn placeholder_path(&self) -> Option<&str> {
        match self {
            Self::FileHeader {
                file_path,
                placeholder: true,
                ..
            }
            | Self::PlaceholderBody { file_path, .. } => Some(file_path.as_str()),
            _ => None,
        }
    }
}

#[derive(Clone, PartialEq)]
pub(super) struct DiffVirtualModel {
    pub(super) items: Vec<DiffFlatItem>,
    pub(super) measured_heights: Vec<Option<f64>>,
    pub(super) sticky_indices: Vec<usize>,
    file_headers: HashMap<String, usize>,
    pub(super) virtual_layout: VirtualLayout,
}

impl Default for DiffVirtualModel {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            measured_heights: Vec::new(),
            sticky_indices: Vec::new(),
            file_headers: HashMap::new(),
            virtual_layout: VirtualLayout::fixed(0, DIFF_LINE_HEIGHT, DIFF_OVERSCAN),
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
            let is_collapsed = section.collapsed(identity, collapsed);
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

        let virtual_layout = VirtualLayout::variable(
            items.len(),
            DIFF_LINE_HEIGHT,
            DIFF_OVERSCAN,
            measured_heights.clone(),
        );
        Self {
            items,
            measured_heights,
            sticky_indices,
            file_headers,
            virtual_layout,
        }
    }
}

impl DiffVirtualModel {
    #[cfg(test)]
    pub(super) fn total_height(&self) -> f64 {
        self.virtual_layout.total_height()
    }

    pub(super) fn has_placeholder(&self) -> bool {
        self.items
            .iter()
            .any(|item| item.placeholder_path().is_some())
    }

    pub(super) fn file_header_index(&self, path: &str) -> Option<usize> {
        self.file_headers.get(path).copied()
    }

    pub(super) fn file_offset(&self, path: &str) -> Option<f64> {
        let index = self.file_header_index(path)?;
        Some(self.virtual_layout.item_offset(index))
    }

    #[cfg(test)]
    pub(super) fn file_at_offset(&self, offset: f64) -> Option<String> {
        if self.items.is_empty() {
            return None;
        }
        let index = self.virtual_layout.index_at_offset(offset);
        self.file_at_index(index)
    }

    pub(super) fn file_at_index(&self, index: usize) -> Option<String> {
        let clamped = index.min(self.items.len().saturating_sub(1));
        for item in self.items[..=clamped].iter().rev() {
            if let Some(path) = item.file_path() {
                return Some(path.to_string());
            }
        }
        None
    }

    pub(super) fn core_range(&self, range: VirtualRange) -> (usize, usize) {
        let count = self.items.len();
        if count == 0 || range.start >= range.end {
            return (0, 0);
        }
        let start = if range.start == 0 {
            0
        } else {
            range
                .start
                .saturating_add(DIFF_OVERSCAN)
                .min(range.end.saturating_sub(1))
        };
        let end = if range.end >= count {
            count
        } else {
            range
                .end
                .saturating_sub(DIFF_OVERSCAN)
                .max(start.saturating_add(1))
                .min(count)
        };
        (start, end)
    }

    pub(super) fn file_at_range(&self, range: VirtualRange) -> Option<String> {
        let (core_start, core_end) = self.core_range(range);
        if core_start >= core_end {
            return None;
        }
        self.file_at_index(core_start)
    }

    pub(super) fn prioritized_placeholder(&self, range: VirtualRange) -> Option<String> {
        let (core_start, core_end) = self.core_range(range);
        if let Some(path) = self.placeholder_in_slice(core_start, core_end) {
            return Some(path);
        }
        self.placeholder_in_slice(range.start, range.end)
    }

    #[cfg(test)]
    pub(super) fn prioritized_placeholder_at(
        &self,
        scroll_top: f64,
        viewport_height: f64,
    ) -> Option<String> {
        let viewport_only = VirtualLayout::variable(
            self.items.len(),
            DIFF_LINE_HEIGHT,
            0,
            self.measured_heights.clone(),
        )
        .visible_range(scroll_top, viewport_height);
        if let Some(path) = self.placeholder_in_slice(viewport_only.start, viewport_only.end) {
            return Some(path);
        }
        let overscan = self
            .virtual_layout
            .visible_range(scroll_top, viewport_height);
        self.placeholder_in_slice(overscan.start, overscan.end)
    }

    fn placeholder_in_slice(&self, start: usize, end: usize) -> Option<String> {
        let end = end.min(self.items.len());
        let start = start.min(end);
        for item in &self.items[start..end] {
            if let Some(path) = item.placeholder_path() {
                return Some(path.to_string());
            }
        }
        None
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct ScrollAnchor {
    path: String,
    row_offset: usize,
    lead_rows: usize,
    tail_rows: usize,
}

impl ScrollAnchor {
    pub(super) fn capture(model: &DiffVirtualModel, range: VirtualRange) -> Option<Self> {
        let (core_start, core_end) = model.core_range(range);
        if core_start >= core_end || core_start == 0 {
            return None;
        }
        let path = model.file_at_index(core_start)?;
        let header_index = model.file_header_index(&path)?;
        Some(Self {
            path,
            row_offset: core_start.saturating_sub(header_index),
            lead_rows: core_start.saturating_sub(range.start).min(DIFF_OVERSCAN),
            tail_rows: range.end.saturating_sub(core_start).min(64),
        })
    }

    pub(super) fn restore(&self, model: &DiffVirtualModel) -> Option<(usize, Vec<usize>)> {
        let header_index = model.file_header_index(&self.path)?;
        let count = model.items.len();
        if count == 0 {
            return None;
        }
        let target = header_index
            .saturating_add(self.row_offset)
            .min(count.saturating_sub(1));
        let pin_start = target.saturating_sub(self.lead_rows);
        let pin_end = target.saturating_add(self.tail_rows).min(count);
        Some((target, (pin_start..pin_end).collect()))
    }
}

#[derive(Default)]
pub(super) struct DiffVirtualModelCache {
    layout_version: u64,
    pub(super) identity: String,
    collapsed: HashSet<String>,
    pub(super) model: DiffVirtualModel,
    version: u64,
}

impl DiffVirtualModelCache {
    pub(super) fn update(
        &mut self,
        layout: &DiffLayoutCache,
        identity: &str,
        collapsed: &HashSet<String>,
    ) -> u64 {
        if self.layout_version == layout.version
            && self.identity == identity
            && self.collapsed == *collapsed
        {
            return self.version;
        }
        self.model = DiffVirtualModel::from((&layout.layout, identity, collapsed));
        self.layout_version = layout.version;
        self.identity.clear();
        self.identity.push_str(identity);
        self.collapsed.clone_from(collapsed);
        self.version = self.version.wrapping_add(1).max(1);
        self.version
    }
}
