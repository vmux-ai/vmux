use std::rc::Rc;

use dioxus::prelude::*;
use vmux_contract::event::{FileDocumentKind, FileResizeEvent, FileViewMode};
use vmux_ui::hooks::send;
use vmux_ui::scroll::ScrollIntoView;

use super::text_geometry::{CellMetrics, GutterWidth};
use super::{EditorFocus, SCROLL_ID};

pub(super) struct ScrolledLineHeight {
    pub(super) mode: FileViewMode,
    pub(super) kind: FileDocumentKind,
    pub(super) cell_height: f64,
}

impl ScrolledLineHeight {
    const NOTE: f64 = 28.0;

    pub(super) fn resolve(self) -> Option<f64> {
        let height =
            match self.mode == FileViewMode::Note && self.kind == FileDocumentKind::Markdown {
                true => Self::NOTE,
                false => self.cell_height,
            };
        (height > 0.0).then_some(height)
    }
}

struct ScrollPosition {
    target_center: f64,
    viewport_height: f64,
}

impl From<ScrollPosition> for f64 {
    fn from(position: ScrollPosition) -> Self {
        (position.target_center - position.viewport_height * 0.5).max(0.0)
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
struct ScrollBox {
    size: (f64, f64),
}

#[derive(Clone, Copy)]
pub(super) struct EditorDom {
    element: Signal<Option<Rc<MountedData>>>,
    field: Signal<Option<Rc<MountedData>>>,
    geometry: Signal<ScrollBox>,
    offset: Signal<(f64, f64)>,
}

impl EditorDom {
    pub(super) fn new() -> Self {
        Self {
            element: use_signal(|| None),
            field: use_signal(|| None),
            geometry: use_signal(ScrollBox::default),
            offset: use_signal(|| (0.0, 0.0)),
        }
    }

    pub(super) fn announce(
        self,
        cell: CellMetrics,
        total_lines: u32,
        mut last: Signal<FileResizeEvent>,
    ) {
        let size = self.geometry.read().size;
        let (cw, ch) = (cell.narrow, cell.height);
        if !cell.measured() || size.0 <= 0.0 {
            return;
        }
        let gutter = GutterWidth(total_lines).columns() as f64 * cw + 48.0;
        let next = FileResizeEvent {
            char_height: ch as f32,
            viewport_height: size.1 as f32,
            wrap_columns: ((size.0 - gutter - 32.0).max(cw) / cw)
                .floor()
                .min(u16::MAX as f64) as u16,
        };
        let previous = last.peek().clone();
        if (previous.char_height - next.char_height).abs() <= 0.01
            && (previous.viewport_height - next.viewport_height).abs() <= 0.01
            && previous.wrap_columns == next.wrap_columns
        {
            return;
        }
        last.set(next.clone());
        let _ = send(&next);
    }

    pub(super) fn scrolled_to(self, offset: (f64, f64)) {
        let mut current = self.offset;
        current.set(offset);
    }

    pub(super) fn resized(self, size: (f64, f64)) {
        let mut geometry = self.geometry;
        if geometry.peek().size == size {
            return;
        }
        geometry.write().size = size;
    }

    pub(super) fn mounted(self, element: Rc<MountedData>) {
        let mut current = self.element;
        current.set(Some(element));
        spawn(async move {
            let Some(element) = self.element.peek().clone() else {
                return;
            };
            let Ok(rect) = element.get_client_rect().await else {
                return;
            };
            let mut geometry = self.geometry;
            geometry.write().size = (rect.size.width, rect.size.height);
        });
    }

    pub(super) fn field_mounted(self, element: Rc<MountedData>) {
        let mut current = self.field;
        current.set(Some(element));
    }

    pub(super) fn scroll_by(self, lines: i32, line_height: f64) {
        let from = self.offset.peek().1;
        ScrollIntoView::element_to(SCROLL_ID, from + lines as f64 * line_height);
    }

    pub(super) fn reset(self) {
        ScrollIntoView::element_to(SCROLL_ID, 0.0);
    }

    pub(super) fn reveal_caret(self) {
        ScrollIntoView::nearest(EditorFocus::FILE_INPUT_ID);
    }

    pub(super) fn center_row(self, row: u32, char_height: f64) {
        let geometry = *self.geometry.peek();
        if char_height <= 0.0 || geometry.size.1 <= 0.0 {
            return;
        }
        ScrollIntoView::element_to(
            SCROLL_ID,
            f64::from(ScrollPosition {
                target_center: row as f64 * char_height + char_height * 0.5,
                viewport_height: geometry.size.1,
            }),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_file_scrolls_by_the_cell_height_its_rows_are_drawn_at() {
        assert_eq!(
            ScrolledLineHeight {
                mode: FileViewMode::Note,
                kind: FileDocumentKind::Text,
                cell_height: 18.0,
            }
            .resolve(),
            Some(18.0)
        );
        assert_eq!(
            ScrolledLineHeight {
                mode: FileViewMode::Editor,
                kind: FileDocumentKind::Markdown,
                cell_height: 18.0,
            }
            .resolve(),
            Some(18.0)
        );
        assert_eq!(
            ScrolledLineHeight {
                mode: FileViewMode::Note,
                kind: FileDocumentKind::Markdown,
                cell_height: 18.0,
            }
            .resolve(),
            Some(ScrolledLineHeight::NOTE)
        );
    }

    #[test]
    fn an_unmeasured_cell_refuses_the_scroll_rather_than_landing_at_zero() {
        assert_eq!(
            ScrolledLineHeight {
                mode: FileViewMode::Note,
                kind: FileDocumentKind::Text,
                cell_height: 0.0,
            }
            .resolve(),
            None
        );
    }

    #[test]
    fn centering_places_the_target_at_the_viewport_midpoint() {
        assert_eq!(
            f64::from(ScrollPosition {
                target_center: 500.0,
                viewport_height: 400.0,
            }),
            300.0
        );
        assert_eq!(
            f64::from(ScrollPosition {
                target_center: 100.0,
                viewport_height: 400.0,
            }),
            0.0
        );
    }
}
