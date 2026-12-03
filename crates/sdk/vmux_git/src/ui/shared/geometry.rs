use std::collections::HashSet;

use dioxus::prelude::*;

use super::layout::{DiffLayout, DiffLayoutCache, DiffSection};
use super::section_body::{DiffRenderWindow, VisibleDiffLayout, VisibleDiffSection};

impl DiffSection {
    fn visible(
        &self,
        index: usize,
        identity: &str,
        collapsed: &HashSet<String>,
        section_start: f64,
        range_start: f64,
        range_end: f64,
    ) -> VisibleDiffSection {
        let collapsed = self.collapsed(identity, collapsed);
        let content_start = section_start
            + self.margin(index)
            + self
                .file_path
                .as_ref()
                .map(|_| DiffRenderWindow::FILE_HEADER_HEIGHT)
                .unwrap_or_default();
        let local_start = (range_start - content_start).max(0.0);
        let local_end = (range_end - content_start).max(0.0);
        let first = if collapsed {
            0
        } else {
            self.row_offsets[1..].partition_point(|end| *end < local_start)
        };
        let end = if collapsed {
            0
        } else {
            self.row_offsets[..self.rows.len()].partition_point(|start| *start <= local_end)
        };
        let total = self.row_offsets.last().copied().unwrap_or_default();
        let top_spacer = self.row_offsets.get(first).copied().unwrap_or_default();
        let bottom_spacer = total - self.row_offsets.get(end).copied().unwrap_or(total);
        VisibleDiffSection {
            index,
            file_path: self.file_path.clone(),
            fingerprint: self.fingerprint,
            placeholder: self.placeholder,
            rows: self.rows[first..end].to_vec(),
            top_spacer,
            bottom_spacer,
        }
    }
}

impl DiffLayout {
    pub(super) fn reveal(
        &self,
        identity: &str,
        collapsed: &HashSet<String>,
        path: &str,
        mut window: Signal<DiffRenderWindow>,
    ) {
        let geometry = DiffGeometry::new(self, identity, collapsed);
        let Some(top) = geometry.file_offset(self, path) else {
            return;
        };
        let height = window.peek().height;
        let next = DiffRenderWindow::at(top, height);
        if *window.peek() != next {
            window.set(next);
        }
    }

    pub(super) fn visible(
        &self,
        identity: &str,
        collapsed: &HashSet<String>,
        geometry: &DiffGeometry,
        window: DiffRenderWindow,
        virtualized: bool,
    ) -> VisibleDiffLayout {
        let (range_start, range_end) = if virtualized {
            window.clamped(geometry.total_height).range()
        } else {
            (0.0, f64::MAX)
        };
        let mut first_visible = None;
        let mut last_visible = 0.0;
        let mut visible = Vec::new();
        let first = geometry
            .ends
            .partition_point(|section_end| *section_end < range_start);
        for (index, section) in self.sections.iter().enumerate().skip(first) {
            let section_start = geometry.starts[index];
            let section_end = geometry.ends[index];
            if section_end < range_start {
                continue;
            }
            if section_start > range_end {
                break;
            }
            first_visible.get_or_insert(section_start);
            last_visible = section_end;
            visible.push(section.visible(
                index,
                identity,
                collapsed,
                section_start,
                range_start,
                range_end,
            ));
        }
        if visible.is_empty() {
            return VisibleDiffLayout {
                top_spacer: geometry.total_height,
                bottom_spacer: 0.0,
                sections: visible,
            };
        }
        let top_spacer = first_visible.unwrap_or_default();
        VisibleDiffLayout {
            top_spacer,
            bottom_spacer: (geometry.total_height - last_visible).max(0.0),
            sections: visible,
        }
    }
}

#[derive(Clone, Default, PartialEq)]
pub(super) struct DiffGeometry {
    pub(super) starts: Vec<f64>,
    pub(super) ends: Vec<f64>,
    pub(super) total_height: f64,
}

impl DiffGeometry {
    pub(super) fn new(layout: &DiffLayout, identity: &str, collapsed: &HashSet<String>) -> Self {
        let mut geometry = Self::default();
        geometry.rebuild_from(layout, identity, collapsed, 0);
        geometry
    }

    fn rebuild_from(
        &mut self,
        layout: &DiffLayout,
        identity: &str,
        collapsed: &HashSet<String>,
        from: usize,
    ) {
        let from = from.min(layout.sections.len());
        self.starts.truncate(from);
        self.ends.truncate(from);
        let mut offset = self.ends.last().copied().unwrap_or_default();
        self.starts
            .reserve(layout.sections.len().saturating_sub(from));
        self.ends
            .reserve(layout.sections.len().saturating_sub(from));
        for (index, section) in layout.sections.iter().enumerate().skip(from) {
            self.starts.push(offset);
            offset += section.height(index, identity, collapsed);
            self.ends.push(offset);
        }
        self.total_height = offset;
    }

    pub(super) fn file_offset(&self, layout: &DiffLayout, path: &str) -> Option<f64> {
        layout
            .sections
            .iter()
            .position(|section| section.file_path.as_deref() == Some(path))
            .map(|index| self.starts[index] + layout.sections[index].margin(index))
    }

    pub(super) fn file_at(&self, layout: &DiffLayout, offset: f64) -> Option<String> {
        if layout.sections.is_empty() {
            return None;
        }
        let index = self.ends.partition_point(|end| *end <= offset);
        let index = index.min(layout.sections.len().saturating_sub(1));
        layout.sections[..=index]
            .iter()
            .rev()
            .find_map(|section| section.file_path.clone())
    }
}

pub(super) struct ScrollAnchor {
    path: String,
    offset: f64,
}

impl ScrollAnchor {
    pub(super) fn capture(layout: &DiffLayout, geometry: &DiffGeometry, top: f64) -> Option<Self> {
        let path = geometry.file_at(layout, top)?;
        let offset = top - geometry.file_offset(layout, &path)?;
        Some(Self { path, offset })
    }

    pub(super) fn restore(&self, layout: &DiffLayout, geometry: &DiffGeometry) -> Option<f64> {
        Some((geometry.file_offset(layout, &self.path)? + self.offset).max(0.0))
    }
}

#[derive(Default)]
pub(super) struct DiffGeometryCache {
    layout_version: u64,
    pub(super) identity: String,
    collapsed: HashSet<String>,
    pub(super) geometry: DiffGeometry,
    version: u64,
}

impl DiffGeometryCache {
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
        let rebuild_all = self.identity != identity || self.collapsed != *collapsed;
        let from = if rebuild_all { 0 } else { layout.changed_from };
        self.geometry
            .rebuild_from(&layout.layout, identity, collapsed, from);
        self.layout_version = layout.version;
        self.identity.clear();
        self.identity.push_str(identity);
        self.collapsed.clone_from(collapsed);
        self.version = self.version.wrapping_add(1).max(1);
        self.version
    }
}
