use std::cmp::Ordering;

use dioxus::html::input_data::MouseButton;
use dioxus::prelude::dioxus_elements::events::{onpointercancel, onpointermove, onpointerup};
use dioxus::prelude::*;
use vmux_api::bookmark::{
    BookmarkContextMenuRequest, BookmarkDropRequest, BookmarkDropSource, BookmarkDropTarget,
};
use vmux_ecs::PageMetadata;
use vmux_ui::hooks::send;
use vmux_ui::platform::Platform;

#[derive(Clone, PartialEq)]
pub(crate) enum BookmarkDragItem {
    Page { metadata: PageMetadata },
    Bookmark { uuid: String },
    Pin { uuid: String, source_index: usize },
    Folder { uuid: String },
}

#[derive(Clone, PartialEq)]
pub(super) enum BookmarkDragTarget {
    Root,
    Folder(String),
    Pin { uuid: String, index: usize },
}

#[derive(Clone, PartialEq)]
pub(crate) struct BookmarkDragState {
    pub(super) item: BookmarkDragItem,
    start_x: f64,
    start_y: f64,
    current_x: f64,
    current_y: f64,
    pub(super) active: bool,
    target: Option<BookmarkDragTarget>,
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

impl PinDragVisual {
    pub(super) fn resolve(state: Option<&BookmarkDragState>, uuid: &str, index: usize) -> Self {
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

    pub(super) fn style(self) -> String {
        if !self.dragging {
            return "transform:none;z-index:auto;pointer-events:auto;transition:transform 140ms ease;"
                .to_string();
        }
        if !self.active {
            return "transform:none;z-index:auto;pointer-events:none;transition:transform 140ms ease;"
                .to_string();
        }
        if self.source {
            return format!(
                "transform:translate3d({}px,{}px,0);z-index:20;pointer-events:none;transition:none;opacity:.9;",
                self.offset_x, self.offset_y
            );
        }
        format!(
            "transform:translate3d({}, {}, 0);z-index:auto;pointer-events:none;transition:transform 140ms ease;",
            Self::grid_offset(self.offset_x as isize),
            Self::grid_offset(self.offset_y as isize)
        )
    }

    fn grid_offset(delta: isize) -> String {
        match delta.cmp(&0) {
            Ordering::Equal => "0px".to_string(),
            Ordering::Greater => {
                format!("calc({}% + {}rem)", delta * 100, delta as f64 * 0.375)
            }
            Ordering::Less => format!(
                "calc({}% - {}rem)",
                delta * 100,
                delta.unsigned_abs() as f64 * 0.375
            ),
        }
    }
}

impl BookmarkDragState {
    pub(crate) fn begin(
        mut state: Signal<Option<Self>>,
        event: &Event<PointerData>,
        item: BookmarkDragItem,
    ) {
        if event.trigger_button() != Some(MouseButton::Primary) {
            return;
        }
        event.prevent_default();
        let coordinates = event.client_coordinates();
        let target = match &item {
            BookmarkDragItem::Pin {
                uuid, source_index, ..
            } => Some(BookmarkDragTarget::Pin {
                uuid: uuid.clone(),
                index: *source_index,
            }),
            _ => None,
        };
        state.set(Some(Self {
            item,
            start_x: coordinates.x,
            start_y: coordinates.y,
            current_x: coordinates.x,
            current_y: coordinates.y,
            active: false,
            target,
        }));
    }

    pub(crate) fn blocks_click(state: Signal<Option<Self>>) -> bool {
        state().is_some_and(|drag| drag.active)
    }

    pub(crate) fn listeners(state: Signal<Option<Self>>) -> Vec<Attribute> {
        if state.read().is_none() {
            return Vec::new();
        }

        vec![
            onpointermove(move |event| Self::update(state, &event)),
            onpointerup(move |event| Self::end(state, &event)),
            onpointercancel(move |event| Self::cancel(state, &event)),
        ]
    }

    fn update(mut state: Signal<Option<Self>>, event: &Event<PointerData>) {
        let Some(mut drag) = state() else {
            return;
        };
        let coordinates = event.client_coordinates();
        let dx = coordinates.x - drag.start_x;
        let dy = coordinates.y - drag.start_y;
        if !drag.active && dx * dx + dy * dy < 16.0 {
            return;
        }
        if !drag.active {
            let _ = send(&BookmarkContextMenuRequest { active: true });
        }
        drag.current_x = coordinates.x;
        drag.current_y = coordinates.y;
        drag.active = true;
        state.set(Some(drag));
    }

    fn perform_drop(item: BookmarkDragItem, target: BookmarkDragTarget) {
        let _ = send(&BookmarkDropRequest {
            source: BookmarkDropSource::from(item),
            target: BookmarkDropTarget::from(target),
        });
    }

    fn clear_after_click(mut state: Signal<Option<Self>>) {
        spawn(async move {
            Platform::sleep(0).await;
            state.set(None);
        });
    }

    fn end(mut state: Signal<Option<Self>>, event: &Event<PointerData>) {
        let Some(mut drag) = state() else {
            return;
        };
        let coordinates = event.client_coordinates();
        let dx = coordinates.x - drag.start_x;
        let dy = coordinates.y - drag.start_y;
        if !drag.active && dx * dx + dy * dy < 16.0 {
            state.set(None);
            return;
        }
        event.prevent_default();
        event.stop_propagation();
        drag.active = true;
        let _ = send(&BookmarkContextMenuRequest { active: false });
        if let Some(target) = drag.target.clone() {
            Self::perform_drop(drag.item.clone(), target);
        }
        state.set(Some(drag));
        Self::clear_after_click(state);
    }

    fn cancel(mut state: Signal<Option<Self>>, event: &Event<PointerData>) {
        event.prevent_default();
        let _ = send(&BookmarkContextMenuRequest { active: false });
        state.set(None);
    }
}

impl BookmarkDragTarget {
    pub(super) fn set(self, mut state: Signal<Option<BookmarkDragState>>) {
        let Some(mut drag) = state() else {
            return;
        };
        if drag.target.as_ref() == Some(&self) {
            return;
        }
        drag.target = Some(self);
        state.set(Some(drag));
    }

    pub(super) fn clear(&self, mut state: Signal<Option<BookmarkDragState>>) {
        let Some(mut drag) = state() else {
            return;
        };
        if drag.target.as_ref() != Some(self) {
            return;
        }
        drag.target = None;
        state.set(Some(drag));
    }

    pub(super) fn is_targeted(&self, state: Signal<Option<BookmarkDragState>>) -> bool {
        state().is_some_and(|drag| drag.active && drag.target.as_ref() == Some(self))
    }
}
