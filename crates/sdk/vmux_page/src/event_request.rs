use std::error::Error;
use std::fmt::{self, Display, Formatter};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use dioxus_html::HtmlEvent;
use serde::Serialize;

pub struct EventRequest(HtmlEvent);

impl EventRequest {
    pub const HEADER: &'static str = "dioxus-data";

    pub fn from_header(value: &str) -> Result<Self, EventRequestError> {
        let json = STANDARD
            .decode(value)
            .map_err(|_| EventRequestError::NotBase64)?;
        let event = serde_json::from_slice(&json).map_err(EventRequestError::NotAnEvent)?;

        Ok(Self(event))
    }

    #[cfg(native_webview)]
    pub(crate) fn deferred_while_blocked(&self) -> bool {
        matches!(
            (self.0.name.as_str(), &self.0.data),
            ("error" | "load", dioxus_html::EventData::Image(_))
                | ("mounted", dioxus_html::EventData::Mounted)
                | ("resize", dioxus_html::EventData::Resize(_))
        )
    }

    #[cfg(native_webview)]
    pub(crate) fn coalesces_with(&self, other: &Self) -> bool {
        self.0.element == other.0.element && self.0.name == other.0.name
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

#[derive(Serialize)]
pub struct EventOutcome {
    #[serde(rename = "preventDefault")]
    prevent_default: bool,
    #[serde(rename = "stopPropagation")]
    stop_propagation: bool,
}

impl EventOutcome {
    pub fn new(prevent_default: bool) -> Self {
        Self {
            prevent_default,
            stop_propagation: false,
        }
    }

    pub fn from_event(prevent_default: bool, stop_propagation: bool) -> Self {
        Self {
            prevent_default,
            stop_propagation,
        }
    }

    pub fn unreadable() -> Self {
        Self::new(false)
    }

    pub fn refused() -> Self {
        Self::from_event(true, true)
    }

    pub fn prevent_default(&self) -> bool {
        self.prevent_default
    }

    pub fn stop_propagation(&self) -> bool {
        self.stop_propagation
    }

    pub fn response_bytes(&self) -> Vec<u8> {
        serde_json::to_vec(self)
            .unwrap_or_else(|_| br#"{"preventDefault":false,"stopPropagation":false}"#.to_vec())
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
        let body = EventOutcome::new(true).response_bytes();

        assert_eq!(
            String::from_utf8(body).expect("json is utf-8"),
            r#"{"preventDefault":true,"stopPropagation":false}"#,
            "native.js reads response.preventDefault and response.stopPropagation"
        );
        let stopped = EventOutcome::from_event(false, true).response_bytes();
        assert_eq!(
            String::from_utf8(stopped).expect("json is utf-8"),
            r#"{"preventDefault":false,"stopPropagation":true}"#
        );
        assert!(EventOutcome::refused().prevent_default());
        assert!(EventOutcome::refused().stop_propagation());
    }
}
