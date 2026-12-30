use std::cmp::Ordering;
use std::fmt;

use vmux_api::bookmark::{BookmarkDropSource, BookmarkDropTarget};
use vmux_ecs::PageMetadata;

#[derive(Clone, PartialEq)]
pub(crate) enum BookmarkDragItem {
    Page { metadata: PageMetadata },
    Bookmark { uuid: String },
    Pin { uuid: String, source_index: usize },
    Folder { uuid: String },
}

#[derive(Clone, PartialEq)]
pub(crate) enum BookmarkDragTarget {
    Root,
    Folder(String),
    Pin { uuid: String, index: usize },
}

#[derive(Clone, PartialEq)]
pub(crate) struct BookmarkDragState {
    pub(crate) item: BookmarkDragItem,
    pub(crate) start_x: f64,
    pub(crate) start_y: f64,
    pub(crate) current_x: f64,
    pub(crate) current_y: f64,
    pub(crate) active: bool,
    pub(crate) target: Option<BookmarkDragTarget>,
}

impl From<(BookmarkDragItem, f64, f64)> for BookmarkDragState {
    fn from((item, x, y): (BookmarkDragItem, f64, f64)) -> Self {
        let target = match &item {
            BookmarkDragItem::Pin {
                uuid, source_index, ..
            } => Some(BookmarkDragTarget::Pin {
                uuid: uuid.clone(),
                index: *source_index,
            }),
            _ => None,
        };
        Self {
            item,
            start_x: x,
            start_y: y,
            current_x: x,
            current_y: y,
            active: false,
            target,
        }
    }
}

impl From<BookmarkDragItem> for BookmarkDropSource {
    fn from(item: BookmarkDragItem) -> Self {
        match item {
            BookmarkDragItem::Page { metadata } => Self::Page { metadata },
            BookmarkDragItem::Bookmark { uuid } => Self::Bookmark { uuid },
            BookmarkDragItem::Pin { uuid, .. } => Self::Pin { uuid },
            BookmarkDragItem::Folder { uuid } => Self::Folder { uuid },
        }
    }
}

impl From<BookmarkDragTarget> for BookmarkDropTarget {
    fn from(target: BookmarkDragTarget) -> Self {
        match target {
            BookmarkDragTarget::Root => Self::Root,
            BookmarkDragTarget::Folder(uuid) => Self::Folder { uuid },
            BookmarkDragTarget::Pin { uuid, .. } => Self::Pin { uuid },
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) struct PinDragVisual {
    offset_x: f64,
    offset_y: f64,
    source: bool,
    active: bool,
    pub(super) dragging: bool,
}

impl From<(Option<&BookmarkDragState>, &str, usize)> for PinDragVisual {
    fn from((state, uuid, index): (Option<&BookmarkDragState>, &str, usize)) -> Self {
        let Some(state) = state.filter(|state| state.active) else {
            return Self::default();
        };
        let BookmarkDragItem::Pin {
            uuid: source_uuid,
            source_index,
            ..
        } = &state.item
        else {
            return Self::default();
        };
        let target_index = match state.target.as_ref() {
            Some(BookmarkDragTarget::Pin { index, .. }) => Some(*index),
            _ => None,
        };
        if source_uuid == uuid {
            return Self {
                offset_x: state.current_x - state.start_x,
                offset_y: state.current_y - state.start_y,
                source: true,
                active: true,
                dragging: true,
            };
        }
        let Some(target_index) = target_index else {
            return Self {
                dragging: true,
                ..Self::default()
            };
        };
        let destination =
            if *source_index < target_index && index > *source_index && index <= target_index {
                index - 1
            } else if target_index < *source_index && index >= target_index && index < *source_index
            {
                index + 1
            } else {
                index
            };
        let column_delta = destination as isize % 4 - index as isize % 4;
        let row_delta = destination as isize / 4 - index as isize / 4;
        Self {
            offset_x: column_delta as f64,
            offset_y: row_delta as f64,
            source: false,
            active: destination != index,
            dragging: true,
        }
    }
}

impl fmt::Display for PinDragVisual {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if !self.dragging {
            return f.write_str(
                "transform:none;z-index:auto;pointer-events:auto;transition:transform 140ms ease;",
            );
        }
        if !self.active {
            return f.write_str(
                "transform:none;z-index:auto;pointer-events:none;transition:transform 140ms ease;",
            );
        }
        if self.source {
            return write!(
                f,
                "transform:translate3d({}px,{}px,0);z-index:20;pointer-events:none;transition:none;opacity:.9;",
                self.offset_x, self.offset_y
            );
        }
        let fmt_offset = |delta: isize| match delta.cmp(&0) {
            Ordering::Equal => "0px".to_string(),
            Ordering::Greater => format!("calc({}% + {}rem)", delta * 100, delta as f64 * 0.375),
            Ordering::Less => format!(
                "calc({}% - {}rem)",
                delta * 100,
                delta.unsigned_abs() as f64 * 0.375
            ),
        };
        write!(
            f,
            "transform:translate3d({}, {}, 0);z-index:auto;pointer-events:none;transition:transform 140ms ease;",
            fmt_offset(self.offset_x as isize),
            fmt_offset(self.offset_y as isize)
        )
    }
}
