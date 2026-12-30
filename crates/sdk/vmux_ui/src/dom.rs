use crate::transport::{HostBinding, HostEffect};

#[derive(Clone, Copy)]
pub struct DomCaret {
    pub element_id: &'static str,
}

impl DomCaret {
    pub fn select_all_in_next_frame(element_id: &str) {
        HostBinding::emit_effect(HostEffect::OfferText {
            element: element_id.to_string(),
        });
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DomSelection {
    pub start: usize,
    pub end: usize,
}

impl From<&str> for DomSelection {
    fn from(element_id: &str) -> Self {
        let (start, end) = HostBinding::with_current(|host| host.event_field_selection(element_id))
            .unwrap_or((0, 0));
        Self { start, end }
    }
}

impl DomSelection {
    pub fn in_field(element_id: &str) -> (usize, usize) {
        let selection = Self::from(element_id);
        (selection.start, selection.end)
    }

    pub fn in_document() -> bool {
        HostBinding::with_current(|host| host.event_document_has_selection()).unwrap_or(false)
    }
}
