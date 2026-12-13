use bevy_ecs::prelude::Component;

pub(super) const MAX_OUTBOX_FRAMES: usize = 256;
pub(super) const MAX_LONG_POLL_MS: u64 = 25_000;

#[derive(Component, Clone, Debug)]
pub struct HttpBridgeOutbox {
    pub(super) epoch: String,
    pub(super) next_cursor: u64,
    pub(super) frames: Vec<(u64, String)>,
}

impl Default for HttpBridgeOutbox {
    fn default() -> Self {
        Self {
            epoch: uuid::Uuid::new_v4().simple().to_string(),
            next_cursor: 0,
            frames: Vec::new(),
        }
    }
}

pub(super) struct PollPayload<'a>(pub(super) &'a HttpBridgeOutbox);

impl PollPayload<'_> {
    pub(super) fn parse_since(uri: &http::Uri) -> u64 {
        uri.query()
            .and_then(|q| q.split('&').find_map(|p| p.strip_prefix("since=")))
            .and_then(|raw| raw.parse::<u64>().ok())
            .unwrap_or(0)
    }

    pub(super) fn parse_wait_ms(uri: &http::Uri) -> u64 {
        uri.query()
            .and_then(|q| q.split('&').find_map(|p| p.strip_prefix("wait_ms=")))
            .and_then(|raw| raw.parse::<u64>().ok())
            .map_or(0, |ms| ms.min(MAX_LONG_POLL_MS))
    }

    pub(super) fn has_pending(self, since: u64) -> bool {
        let reset = since > self.0.next_cursor
            || (since > 0
                && self
                    .0
                    .frames
                    .first()
                    .is_some_and(|(oldest, _)| *oldest > since.saturating_add(1)));
        reset || self.0.frames.iter().any(|(cursor, _)| *cursor > since)
    }

    pub(super) fn encode_since(self, since: u64) -> serde_json::Value {
        let reset = since > self.0.next_cursor
            || (since > 0
                && self
                    .0
                    .frames
                    .first()
                    .is_some_and(|(oldest, _)| *oldest > since.saturating_add(1)));
        let values: Vec<serde_json::Value> = self
            .0
            .frames
            .iter()
            .filter(|(cursor, _)| *cursor > since)
            .filter_map(|(_, json)| serde_json::from_str::<serde_json::Value>(json).ok())
            .collect();
        serde_json::json!({
            "cursor": self.0.next_cursor,
            "epoch": self.0.epoch,
            "reset": reset,
            "frames": values,
        })
    }
}
