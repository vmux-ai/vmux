use crate::transport::{HostBinding, HostEffect};

#[derive(Clone, Copy)]
pub struct DomCaret<'a>(pub &'a str);

impl From<DomCaret<'_>> for bool {
    fn from(caret: DomCaret<'_>) -> Self {
        Self::from(HostEffect::OfferText {
            element: caret.0.to_string(),
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DomSelection {
    pub start: usize,
    pub end: usize,
}

impl From<&str> for DomSelection {
    fn from(element_id: &str) -> Self {
        let (start, end) = HostBinding::current()
            .and_then(|binding| {
                binding
                    .0
                    .field_selection
                    .as_ref()
                    .map(|handler| handler(element_id))
            })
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
        HostBinding::current().is_some_and(|binding| {
            binding
                .0
                .document_has_selection
                .as_ref()
                .is_some_and(|handler| handler())
        })
    }
}
