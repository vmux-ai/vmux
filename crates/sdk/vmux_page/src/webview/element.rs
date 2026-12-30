use std::any::Any;
use std::future::{Future, ready};
use std::pin::Pin;

use dioxus_core::ElementId;
use dioxus_html::geometry::{PixelsRect, PixelsSize, PixelsVector2D};
use dioxus_html::{MountedResult, RenderedElementBacking, ScrollBehavior, ScrollToOptions};

use crate::webview::dom_request::{DomRequest, Measure, RequestQueue};
use crate::webview::measurement::{Measurement, PendingReads};

type Answer<T> = Pin<Box<dyn Future<Output = MountedResult<T>>>>;

#[derive(Clone)]
pub(crate) struct Element {
    pub(crate) node: ElementId,
    pub(crate) requests: RequestQueue,
    pub(crate) reads: PendingReads,
}

impl RenderedElementBacking for Element {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn set_focus(&self, focus: bool) -> Answer<()> {
        (&self.requests).extend([DomRequest::FocusNode {
            node: self.node.0,
            focus,
        }]);
        Box::pin(ready(Ok(())))
    }

    fn scroll(&self, coordinates: PixelsVector2D, behavior: ScrollBehavior) -> Answer<()> {
        (&self.requests).extend([DomRequest::from((self.node, coordinates, behavior))]);
        Box::pin(ready(Ok(())))
    }

    fn scroll_to(&self, options: ScrollToOptions) -> Answer<()> {
        (&self.requests).extend([DomRequest::from((self.node, options))]);
        Box::pin(ready(Ok(())))
    }

    fn get_client_rect(&self) -> Answer<PixelsRect> {
        let measured = Measurement::from((&self.reads, true));
        (&self.requests).extend([DomRequest::MeasureNode {
            node: self.node.0,
            token: measured.token,
            what: Measure::Rect,
        }]);

        Box::pin(async move {
            let [x, y, width, height] = measured.await?;

            Ok(PixelsRect::new(
                (x, y).into(),
                PixelsSize::new(width, height),
            ))
        })
    }

    fn get_scroll_size(&self) -> Answer<PixelsSize> {
        let measured = Measurement::from((&self.reads, true));
        (&self.requests).extend([DomRequest::MeasureNode {
            node: self.node.0,
            token: measured.token,
            what: Measure::ScrollSize,
        }]);

        Box::pin(async move {
            let [width, height, _, _] = measured.await?;

            Ok(PixelsSize::new(width, height))
        })
    }

    fn get_scroll_offset(&self) -> Answer<PixelsVector2D> {
        let measured = Measurement::from((&self.reads, true));
        (&self.requests).extend([DomRequest::MeasureNode {
            node: self.node.0,
            token: measured.token,
            what: Measure::ScrollOffset,
        }]);

        Box::pin(async move {
            let [x, y, _, _] = measured.await?;

            Ok(PixelsVector2D::new(x, y))
        })
    }
}
