use wry::http::HeaderMap;

#[derive(Default)]
pub(crate) struct EventSelection {
    pub(crate) field: Option<(String, usize, usize)>,
    pub(crate) document: bool,
}

impl From<&HeaderMap> for EventSelection {
    fn from(headers: &HeaderMap) -> Self {
        let field = headers
            .get(Self::FIELD)
            .and_then(|value| value.to_str().ok())
            .and_then(|reported| {
                let (rest, end) = reported.rsplit_once(':')?;
                let (element, start) = rest.rsplit_once(':')?;
                Some((element.to_string(), start.parse().ok()?, end.parse().ok()?))
            });
        Self {
            field,
            document: headers
                .get(Self::DOCUMENT)
                .is_some_and(|value| value == "1"),
        }
    }
}

impl EventSelection {
    const DOCUMENT: &'static str = "x-vmux-selected";
    const FIELD: &'static str = "x-vmux-caret";
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reported(field: &str, document: &str) -> EventSelection {
        let mut headers = HeaderMap::new();
        headers.insert(
            EventSelection::FIELD,
            field.parse().expect("a header value"),
        );
        headers.insert(
            EventSelection::DOCUMENT,
            document.parse().expect("a header value"),
        );

        EventSelection::from(&headers)
    }

    fn field_range(selection: &EventSelection, element_id: &str) -> (usize, usize) {
        match &selection.field {
            Some((id, start, end)) if id == element_id => (*start, *end),
            _ => (0, 0),
        }
    }

    #[test]
    fn a_caret_header_answers_for_the_field_it_names_and_no_other() {
        let selection = reported("vmux:prompt:3:7", "1");

        assert_eq!(field_range(&selection, "vmux:prompt"), (3, 7));
        assert_eq!(field_range(&selection, "somewhere-else"), (0, 0));
        assert!(selection.document);
    }

    #[test]
    fn an_event_that_reports_nothing_has_nothing_selected() {
        let selection = EventSelection::from(&HeaderMap::new());

        assert_eq!(field_range(&selection, "vmux:prompt"), (0, 0));
        assert!(!selection.document);
    }
}
