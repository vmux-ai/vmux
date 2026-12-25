#[derive(Clone, Copy)]
pub struct DomCaret {
    element_id: &'static str,
}

impl DomCaret {
    pub fn in_field(element_id: &'static str) -> Self {
        Self { element_id }
    }

    pub fn place(self, byte: usize) {
        crate::transport::HostBinding::emit_effect(crate::transport::HostEffect::PlaceCaret {
            element: self.element_id.to_string(),
            byte,
        });
    }

    pub fn select_all_in(element_id: &str) {
        crate::transport::HostBinding::emit_effect(crate::transport::HostEffect::SelectText {
            element: element_id.to_string(),
        });
    }

    pub fn select_all_in_next_frame(element_id: &str) {
        crate::transport::HostBinding::emit_effect(crate::transport::HostEffect::OfferText {
            element: element_id.to_string(),
        });
    }

    pub fn select_all(self) {
        Self::select_all_in(self.element_id);
    }

    pub fn select_all_from_start_next_frame(self) {
        Self::select_all_in_next_frame(self.element_id);
    }

    pub fn place_at_end(self) {
        crate::transport::HostBinding::emit_effect(crate::transport::HostEffect::CaretToEnd {
            element: self.element_id.to_string(),
        });
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DomSelection {
    pub start: usize,
    pub end: usize,
}

impl DomSelection {
    pub fn caret_in(element_id: &str) -> usize {
        Self::of_field(element_id).start
    }

    pub fn in_field(element_id: &str) -> (usize, usize) {
        let selection = Self::of_field(element_id);
        (selection.start, selection.end)
    }

    pub fn of_field(element_id: &str) -> Self {
        let (start, end) = crate::transport::HostBinding::with_current(|host| {
            host.event_field_selection(element_id)
        })
        .unwrap_or((0, 0));
        Self { start, end }
    }

    pub fn in_document() -> bool {
        crate::transport::HostBinding::with_current(|host| host.event_document_has_selection())
            .unwrap_or(false)
    }
}
