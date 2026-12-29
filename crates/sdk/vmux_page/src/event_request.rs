use std::error::Error;
use std::fmt::{self, Display, Formatter};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use dioxus_html::HtmlEvent;
use serde::Serialize;

pub struct EventRequest(pub(crate) HtmlEvent);

impl EventRequest {
    pub const HEADER: &'static str = "dioxus-data";

    pub fn from_header(value: &str) -> Result<Self, EventRequestError> {
        let json = STANDARD
            .decode(value)
            .map_err(|_| EventRequestError::NotBase64)?;
        let event = serde_json::from_slice(&json).map_err(EventRequestError::NotAnEvent)?;

        Ok(Self(event))
    }
}

impl From<EventRequest> for HtmlEvent {
    fn from(value: EventRequest) -> Self {
        value.0
    }
}

#[derive(Debug)]
pub enum EventRequestError {
    NotBase64,
    NotAnEvent(serde_json::Error),
}

impl Display for EventRequestError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotBase64 => write!(f, "the {} header is not base64", EventRequest::HEADER),
            Self::NotAnEvent(error) => write!(f, "not an event: {error}"),
        }
    }
}

impl Error for EventRequestError {}

#[derive(Default, Serialize)]
pub struct EventOutcome {
    #[serde(rename = "preventDefault")]
    prevent_default: bool,
    #[serde(rename = "stopPropagation")]
    stop_propagation: bool,
}

impl From<(bool, bool)> for EventOutcome {
    fn from((prevent_default, stop_propagation): (bool, bool)) -> Self {
        Self {
            prevent_default,
            stop_propagation,
        }
    }
}

impl From<&EventOutcome> for Vec<u8> {
    fn from(outcome: &EventOutcome) -> Self {
        serde_json::to_vec(outcome)
            .unwrap_or_else(|_| br#"{"preventDefault":false,"stopPropagation":false}"#.to_vec())
    }
}

impl From<EventOutcome> for Vec<u8> {
    fn from(outcome: EventOutcome) -> Self {
        Self::from(&outcome)
    }
}

impl EventOutcome {
    pub fn prevent_default(&self) -> bool {
        self.prevent_default
    }
}

#[cfg(test)]
mod tests {
    use dioxus_core::ElementId;
    use dioxus_html::{EventData, SerializedMouseData};

    use super::*;

    #[test]
    fn an_event_survives_the_encoding_the_page_puts_it_through() {
        let sent = HtmlEvent {
            element: ElementId(7),
            name: "click".to_string(),
            bubbles: true,
            data: EventData::Mouse(SerializedMouseData::default()),
        };
        let header = STANDARD.encode(serde_json::to_vec(&sent).expect("an event serializes"));

        let received = EventRequest::from_header(&header).expect("the page encodes exactly this");

        let received: HtmlEvent = received.into();

        assert_eq!(received.element, ElementId(7));
        assert_eq!(received.name, "click");
        assert!(received.bubbles);
    }

    #[test]
    fn a_header_that_is_not_base64_is_refused_rather_than_read_as_an_event() {
        assert!(matches!(
            EventRequest::from_header("not base64!!"),
            Err(EventRequestError::NotBase64)
        ));
    }

    #[test]
    fn valid_base64_that_is_not_an_event_is_refused_distinctly() {
        let header = STANDARD.encode(r#"{"something":"else"}"#);

        assert!(matches!(
            EventRequest::from_header(&header),
            Err(EventRequestError::NotAnEvent(_))
        ));
    }

    #[test]
    fn the_verdict_uses_the_field_name_the_interpreter_reads() {
        let body = Vec::<u8>::from(EventOutcome::from((true, false)));

        assert_eq!(
            String::from_utf8(body).expect("json is utf-8"),
            r#"{"preventDefault":true,"stopPropagation":false}"#,
            "native.js reads response.preventDefault and response.stopPropagation"
        );
        let stopped = Vec::<u8>::from(EventOutcome::from((false, true)));
        assert_eq!(
            String::from_utf8(stopped).expect("json is utf-8"),
            r#"{"preventDefault":false,"stopPropagation":true}"#
        );
        let refused = EventOutcome::from((true, true));
        assert!(refused.prevent_default());
        assert!(refused.stop_propagation);
    }
}
