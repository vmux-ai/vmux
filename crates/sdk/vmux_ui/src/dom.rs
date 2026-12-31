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
        let (start, end) = HostBinding::try_from(())
            .ok()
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DocumentSelection;

impl From<DocumentSelection> for bool {
    fn from(_: DocumentSelection) -> Self {
        HostBinding::try_from(()).ok().is_some_and(|binding| {
            binding
                .0
                .document_has_selection
                .as_ref()
                .is_some_and(|handler| handler())
        })
    }
}
