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
        crate::transport::HostBinding::emit_effect(crate::transport::HostEffect::ToggleMedia {
            element: self.element_id.clone(),
        });
    }
}
