use std::rc::Rc;

use dioxus::prelude::*;
use vmux_contract::event::{FileDocumentKind, FileViewMode};
use vmux_ui::scroll::ScrollIntoView;

use super::SCROLL_ID;

pub(super) struct ScrolledLineHeight {
    pub(super) mode: FileViewMode,
    pub(super) kind: FileDocumentKind,
    pub(super) cell_height: f64,
}

impl ScrolledLineHeight {
    const NOTE: f64 = 28.0;
}

impl From<ScrolledLineHeight> for Option<f64> {
    fn from(height: ScrolledLineHeight) -> Self {
        let resolved =
            match height.mode == FileViewMode::Note && height.kind == FileDocumentKind::Markdown {
                true => ScrolledLineHeight::NOTE,
                false => height.cell_height,
            };
        (resolved > 0.0).then_some(resolved)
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
pub(super) struct ScrollBox {
    pub(super) size: (f64, f64),
}

#[derive(Clone, Copy)]
pub(super) struct EditorDom {
    element: Signal<Option<Rc<MountedData>>>,
    field: Signal<Option<Rc<MountedData>>>,
    pub(super) geometry: Signal<ScrollBox>,
    pub(super) offset: Signal<(f64, f64)>,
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
            Option::<f64>::from(ScrolledLineHeight {
                mode: FileViewMode::Note,
                kind: FileDocumentKind::Text,
                cell_height: 18.0,
            }),
            Some(18.0)
        );
        assert_eq!(
            Option::<f64>::from(ScrolledLineHeight {
                mode: FileViewMode::Editor,
                kind: FileDocumentKind::Markdown,
                cell_height: 18.0,
            }),
            Some(18.0)
        );
        assert_eq!(
            Option::<f64>::from(ScrolledLineHeight {
                mode: FileViewMode::Note,
                kind: FileDocumentKind::Markdown,
                cell_height: 18.0,
            }),
            Some(ScrolledLineHeight::NOTE)
        );
    }

    #[test]
    fn an_unmeasured_cell_refuses_the_scroll_rather_than_landing_at_zero() {
        assert_eq!(
            Option::<f64>::from(ScrolledLineHeight {
                mode: FileViewMode::Note,
                kind: FileDocumentKind::Text,
                cell_height: 0.0,
            }),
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
