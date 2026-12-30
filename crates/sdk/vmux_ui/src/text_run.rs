use std::future::ready;

use crate::transport::{HostBinding, HostMeasurement};

pub struct TextRun {
    element_id: String,
}

impl TextRun {
    pub fn in_element(element_id: impl Into<String>) -> Self {
        Self {
            element_id: element_id.into(),
        }
    }

    pub async fn offset_at(&self, x: f64, y: f64) -> Option<u32> {
        let answer = HostBinding::current()
            .and_then(|binding| {
                binding.0.measure.as_ref().map(|handler| {
                    handler(HostMeasurement::TextOffsetAt {
                        element: self.element_id.clone(),
                        x,
                        y,
                    })
                })
            })
            .unwrap_or_else(|| Box::pin(ready(None)));
        answer.await
    }
}
