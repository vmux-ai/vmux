use std::future::ready;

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
        let answer = crate::transport::HostBinding::with_current(|host| match &host.measure {
            Some(handler) => handler(crate::transport::HostMeasurement::TextOffsetAt {
                element: self.element_id.clone(),
                x,
                y,
            }),
            None => Box::pin(ready(None)),
        })
        .unwrap_or_else(|_| Box::pin(ready(None)));
        answer.await
    }
}
