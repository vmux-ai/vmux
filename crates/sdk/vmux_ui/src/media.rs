use crate::transport::HostEffect;
pub struct MediaElement {
    element_id: String,
}

impl MediaElement {
    pub fn with_id(element_id: impl Into<String>) -> Self {
        Self {
            element_id: element_id.into(),
        }
    }

    pub fn toggle_playback(&self) {
        let _ = bool::from(HostEffect::ToggleMedia {
            element: self.element_id.clone(),
        });
    }
}
