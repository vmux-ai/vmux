use std::time::Instant;

use bevy_ecs::prelude::{Entity, Message};
use cef::{Browser, Frame, ImplFrame, ImplListValue, ListValue};
use vmux_channel::ChannelSender;
use vmux_time::ClockHandle;

use crate::v8::cef_string_into_string;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistorySwipeDirection {
    Back,
    Forward,
}

impl HistorySwipeDirection {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "back" => Some(Self::Back),
            "forward" => Some(Self::Forward),
            _ => None,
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

impl HistorySwipeRaw {
    pub fn valid_token(token: &str) -> bool {
        token.len() == 32 && token.bytes().all(|byte| byte.is_ascii_hexdigit())
    }
}

pub struct HistorySwipeHandler {
    webview: Entity,
    sender: ChannelSender<HistorySwipeRaw>,
}

impl HistorySwipeHandler {
    pub fn new(webview: Entity, sender: ChannelSender<HistorySwipeRaw>) -> Self {
        Self { webview, sender }
    }

    pub(crate) fn handle_message(
        &self,
        _browser: &mut Browser,
        frame: &mut Frame,
        args: Option<ListValue>,
    ) {
        let at = ClockHandle::default().now();
        if frame.is_main() == 0 {
            return;
        }
        let Some(args) = args else {
            return;
        };
        let Some(direction) = HistorySwipeDirection::parse(&cef_string_into_string(args.string(0)))
        else {
            return;
        };
        let token = cef_string_into_string(args.string(1));
        if !HistorySwipeRaw::valid_token(&token) {
            return;
        }
        let _ = self.sender.send(HistorySwipeRaw {
            at,
            webview: self.webview,
            page_url: cef_string_into_string(frame.url()),
            token,
            direction,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_history_channel_accepts_only_a_direction_and_fixed_size_document_token() {
        assert_eq!(
            HistorySwipeDirection::parse("back"),
            Some(HistorySwipeDirection::Back)
        );
        assert_eq!(
            HistorySwipeDirection::parse("forward"),
            Some(HistorySwipeDirection::Forward)
        );
        for value in ["reload", "https://example.com", "", "back:forward"] {
            assert!(HistorySwipeDirection::parse(value).is_none());
        }
        assert!(HistorySwipeRaw::valid_token(
            "0123456789abcdef0123456789abcdef"
        ));
        for value in [
            "",
            "0123456789abcdef",
            "0123456789abcdef0123456789abcdeg",
            "0123456789abcdef0123456789abcdef00",
        ] {
            assert!(!HistorySwipeRaw::valid_token(value));
        }
    }
}
