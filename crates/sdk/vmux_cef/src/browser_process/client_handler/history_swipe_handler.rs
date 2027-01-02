use std::time::Instant;

use bevy_ecs::prelude::{Entity, Message};
use cef::{Browser, Frame, ImplFrame, ImplListValue, ListValue};
use vmux_ecs::channel::ChannelSender;
use vmux_time::ClockHandle;

use super::HandledClientMessage;
use crate::v8::cef_string_into_string;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistorySwipeDirection {
    Back,
    Forward,
}

impl TryFrom<&str> for HistorySwipeDirection {
    type Error = ();

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        match value {
            "back" => Ok(Self::Back),
            "forward" => Ok(Self::Forward),
            _ => Err(()),
        }
    }
}

#[derive(Message)]
pub struct HistorySwipeRaw {
    pub at: Instant,
    pub webview: Entity,
    pub page_url: String,
    pub token: String,
    pub direction: HistorySwipeDirection,
}

impl TryFrom<(Instant, Entity, String, &str, String)> for HistorySwipeRaw {
    type Error = ();

    fn try_from(
        (at, webview, page_url, direction, token): (Instant, Entity, String, &str, String),
    ) -> Result<Self, Self::Error> {
        let direction = HistorySwipeDirection::try_from(direction)?;
        if token.len() != 32 || !token.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(());
        }
        Ok(Self {
            at,
            webview,
            page_url,
            token,
            direction,
        })
    }
}

pub struct HistorySwipeHandler {
    webview: Entity,
    sender: ChannelSender<HistorySwipeRaw>,
}

impl From<(Entity, ChannelSender<HistorySwipeRaw>)> for HistorySwipeHandler {
    fn from((webview, sender): (Entity, ChannelSender<HistorySwipeRaw>)) -> Self {
        Self { webview, sender }
    }
}

impl
    From<(
        &HistorySwipeHandler,
        &mut Browser,
        &mut Frame,
        Option<ListValue>,
    )> for HandledClientMessage
{
    fn from(
        (handler, _browser, frame, args): (
            &HistorySwipeHandler,
            &mut Browser,
            &mut Frame,
            Option<ListValue>,
        ),
    ) -> Self {
        let at = Instant::from(&ClockHandle::default());
        if frame.is_main() == 0 {
            return Self;
        }
        let Some(args) = args else {
            return Self;
        };
        let direction = cef_string_into_string(args.string(0));
        let token = cef_string_into_string(args.string(1));
        if let Ok(event) = HistorySwipeRaw::try_from((
            at,
            handler.webview,
            cef_string_into_string(frame.url()),
            direction.as_str(),
            token,
        )) {
            let _ = handler.sender.send(event);
        }
        Self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_history_channel_accepts_only_a_direction_and_fixed_size_document_token() {
        let at = Instant::from(&ClockHandle::default());
        let valid_token = "0123456789abcdef0123456789abcdef";
        assert_eq!(
            HistorySwipeDirection::try_from("back"),
            Ok(HistorySwipeDirection::Back)
        );
        assert_eq!(
            HistorySwipeDirection::try_from("forward"),
            Ok(HistorySwipeDirection::Forward)
        );
        for value in ["reload", "https://example.com", "", "back:forward"] {
            assert!(HistorySwipeDirection::try_from(value).is_err());
        }
        assert!(
            HistorySwipeRaw::try_from((
                at,
                Entity::PLACEHOLDER,
                "https://example.com".to_string(),
                "back",
                valid_token.to_string(),
            ))
            .is_ok()
        );
        for value in [
            "",
            "0123456789abcdef",
            "0123456789abcdef0123456789abcdeg",
            "0123456789abcdef0123456789abcdef00",
        ] {
            assert!(
                HistorySwipeRaw::try_from((
                    at,
                    Entity::PLACEHOLDER,
                    "https://example.com".to_string(),
                    "back",
                    value.to_string(),
                ))
                .is_err()
            );
        }
    }
}
