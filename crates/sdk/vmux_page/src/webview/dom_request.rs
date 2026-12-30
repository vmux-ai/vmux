use std::cell::{Cell, RefCell};
use std::mem;
use std::rc::Rc;
use std::task::Waker;

use dioxus_core::ElementId;
use dioxus_html::geometry::PixelsVector2D;
use dioxus_html::{ScrollBehavior, ScrollLogicalPosition, ScrollToOptions};
use serde::Serialize;

#[derive(Clone, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum DomRequest {
    Remount,
    AnimateHeight {
        element: String,
        duration_ms: u32,
    },
    AnimateLayout {
        element: String,
        duration_ms: u32,
    },
    Focus {
        element: String,
    },
    ShowPopover {
        element: String,
    },
    ScrollIntoView {
        element: String,
    },
    ScrollIntoViewVertical {
        element: String,
    },
    ScrollTo {
        element: String,
        top: f64,
        behavior: &'static str,
    },
    PreserveScroll,
    SelectAll {
        element: String,
    },
    OfferText {
        element: String,
    },
    ToggleMedia {
        element: String,
    },
    PlaceCaret {
        element: String,
        byte: usize,
    },
    CaretToEnd {
        element: String,
    },
    RunScript {
        script: String,
    },
    RevealElement {
        elements: Vec<String>,
        block: &'static str,
    },
    TextOffsetAtPoint {
        element: String,
        token: u64,
        x: f64,
        y: f64,
    },
    SectionAtTop {
        element: String,
        token: u64,
    },
    ScrollSection {
        container: String,
        element: String,
        behavior: &'static str,
    },
    FocusNode {
        node: usize,
        focus: bool,
    },
    ScrollNode {
        node: usize,
        x: f64,
        y: f64,
        behavior: &'static str,
    },
    RevealNode {
        node: usize,
        behavior: &'static str,
        block: &'static str,
        inline: &'static str,
    },
    MeasureNode {
        node: usize,
        token: u64,
        what: Measure,
    },
    WatchWindowDismiss {
        token: u64,
    },
    WatchOutsideDismiss {
        token: u64,
        element: String,
        open_attribute: Option<String>,
    },
    WatchDropdownDismiss {
        token: u64,
        element: String,
        activation: u64,
    },
    CancelWatch {
        token: u64,
    },
}

#[derive(Clone, Serialize)]
pub(crate) struct QueuedDomRequest {
    epoch: u64,
    revision: u64,
    #[serde(flatten)]
    pub(crate) request: DomRequest,
}

impl QueuedDomRequest {
    #[cfg(test)]
    pub(crate) fn request(&self) -> &DomRequest {
        &self.request
    }
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Measure {
    Rect,
    ScrollSize,
    ScrollOffset,
}

impl From<(ElementId, PixelsVector2D, ScrollBehavior)> for DomRequest {
    fn from((node, to, behavior): (ElementId, PixelsVector2D, ScrollBehavior)) -> Self {
        Self::ScrollNode {
            node: node.0,
            x: to.x,
            y: to.y,
            behavior: match behavior {
                ScrollBehavior::Instant => "instant",
                ScrollBehavior::Smooth => "smooth",
            },
        }
    }
}

impl From<(ElementId, ScrollToOptions)> for DomRequest {
    fn from((node, options): (ElementId, ScrollToOptions)) -> Self {
        let alignment = |position: ScrollLogicalPosition| match position {
            ScrollLogicalPosition::Start => "start",
            ScrollLogicalPosition::Center => "center",
            ScrollLogicalPosition::End => "end",
            ScrollLogicalPosition::Nearest => "nearest",
        };
        Self::RevealNode {
            node: node.0,
            behavior: match options.behavior {
                ScrollBehavior::Instant => "instant",
                ScrollBehavior::Smooth => "smooth",
            },
            block: alignment(options.vertical),
            inline: alignment(options.horizontal),
        }
    }
}

#[derive(Clone)]
pub(crate) struct RequestQueue {
    queued: Rc<RefCell<Vec<QueuedDomRequest>>>,
    ipc_epoch: Rc<Cell<u64>>,
    navigation_revision: Rc<Cell<u64>>,
    waker: Option<Waker>,
}

impl Default for RequestQueue {
    fn default() -> Self {
        Self::from((Rc::new(Cell::new(1)), Rc::new(Cell::new(1))))
    }
}

impl From<(Rc<Cell<u64>>, Rc<Cell<u64>>)> for RequestQueue {
    fn from((ipc_epoch, navigation_revision): (Rc<Cell<u64>>, Rc<Cell<u64>>)) -> Self {
        Self {
            queued: Rc::default(),
            ipc_epoch,
            navigation_revision,
            waker: None,
        }
    }
}

impl From<&crate::Embedding> for RequestQueue {
    fn from(embed: &crate::Embedding) -> Self {
        Self {
            queued: Rc::default(),
            ipc_epoch: embed.ipc_epoch.clone(),
            navigation_revision: embed.navigation_revision.clone(),
            waker: Some(embed.waker.clone()),
        }
    }
}

impl From<(&RequestQueue, DomRequest)> for QueuedDomRequest {
    fn from((queue, request): (&RequestQueue, DomRequest)) -> Self {
        Self {
            epoch: queue.ipc_epoch.get(),
            revision: queue.navigation_revision.get(),
            request,
        }
    }
}

impl Extend<DomRequest> for &RequestQueue {
    fn extend<T: IntoIterator<Item = DomRequest>>(&mut self, iter: T) {
        let Ok(mut queued) = self.queued.try_borrow_mut() else {
            return;
        };
        let mut pushed = false;
        for request in iter {
            queued.push(QueuedDomRequest::from((*self, request)));
            pushed = true;
        }
        drop(queued);
        if pushed && let Some(waker) = &self.waker {
            waker.wake_by_ref();
        }
    }
}

pub(crate) struct TakenDomRequests(pub(crate) Vec<QueuedDomRequest>);

impl From<&RequestQueue> for TakenDomRequests {
    fn from(queue: &RequestQueue) -> Self {
        let Ok(mut queued) = queue.queued.try_borrow_mut() else {
            return Self(Vec::new());
        };

        Self(mem::take(&mut *queued))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_request_kind_is_a_case_the_shim_handles() {
        let requests = [
            DomRequest::AnimateHeight {
                element: "e".into(),
                duration_ms: 160,
            },
            DomRequest::Remount,
            DomRequest::Focus {
                element: "e".into(),
            },
            DomRequest::ShowPopover {
                element: "e".into(),
            },
            DomRequest::ScrollIntoView {
                element: "e".into(),
            },
            DomRequest::ScrollIntoViewVertical {
                element: "e".into(),
            },
            DomRequest::ScrollTo {
                element: "e".into(),
                top: 0.0,
                behavior: "instant",
            },
            DomRequest::PreserveScroll,
            DomRequest::SelectAll {
                element: "e".into(),
            },
            DomRequest::OfferText {
                element: "e".into(),
            },
            DomRequest::ToggleMedia {
                element: "e".into(),
            },
            DomRequest::PlaceCaret {
                element: "e".into(),
                byte: 0,
            },
            DomRequest::RunScript {
                script: "return;".into(),
            },
            DomRequest::WatchWindowDismiss { token: 1 },
            DomRequest::WatchOutsideDismiss {
                token: 2,
                element: "e".into(),
                open_attribute: Some("data-open".into()),
            },
            DomRequest::WatchDropdownDismiss {
                token: 3,
                element: "e".into(),
                activation: 1,
            },
            DomRequest::CancelWatch { token: 1 },
        ];

        for request in requests {
            let json = serde_json::to_value(&request).expect("a request serializes");
            let kind = json["kind"].as_str().expect("every request is tagged");
            assert!(
                super::super::shim::WRY_HOST_SHIM.contains(&format!("case '{kind}':")),
                "the shim has no case for `{kind}`, so the page ignores it"
            );
        }
    }

    #[test]
    fn queued_request_carries_document_identity() {
        let queue = RequestQueue::from((Rc::new(Cell::new(7)), Rc::new(Cell::new(11))));
        let request = QueuedDomRequest::from((&queue, DomRequest::Remount));

        let json = serde_json::to_value(&request).unwrap();

        assert_eq!(json["epoch"], 7);
        assert_eq!(json["revision"], 11);
    }
}
