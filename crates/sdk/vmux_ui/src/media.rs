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
        let _ =
            crate::transport::HostBinding::with_current(|host| host.toggle_media(&self.element_id));
    }
}
