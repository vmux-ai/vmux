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
        let answer = crate::transport::HostBinding::with_current(|host| {
            host.text_offset_at(&self.element_id, x, y)
        })
        .unwrap_or_else(|_| Box::pin(std::future::ready(None)));
        answer.await
    }
}
