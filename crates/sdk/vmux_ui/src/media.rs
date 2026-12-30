use crate::transport::HostEffect;

pub struct MediaElement {
    pub element_id: String,
}

impl From<MediaElement> for HostEffect {
    fn from(media: MediaElement) -> Self {
        Self::ToggleMedia {
            element: media.element_id,
        }
    }
}
