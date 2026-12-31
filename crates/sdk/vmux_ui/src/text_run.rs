use std::future::{Future, IntoFuture, ready};
use std::pin::Pin;

use crate::transport::{HostBinding, HostMeasurement};

pub struct TextRun {
    pub element_id: String,
    pub x: f64,
    pub y: f64,
}

impl IntoFuture for TextRun {
    type Output = Option<u32>;
    type IntoFuture = Pin<Box<dyn Future<Output = Option<u32>>>>;

    fn into_future(self) -> Self::IntoFuture {
        HostBinding::try_from(())
            .ok()
            .and_then(|binding| {
                binding.0.measure.as_ref().map(|handler| {
                    handler(HostMeasurement::TextOffsetAt {
                        element: self.element_id.clone(),
                        x: self.x,
                        y: self.y,
                    })
                })
            })
            .unwrap_or_else(|| Box::pin(ready(None)))
    }
}
