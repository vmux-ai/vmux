use bevy_ecs::prelude::Component;

pub(super) const MAX_OUTBOX_FRAMES: usize = 256;
pub(super) const MAX_LONG_POLL_MS: u64 = 25_000;

#[derive(Component, Clone, Debug)]
pub struct WebSessionOutbox {
    pub(super) epoch: String,
    pub(super) next_cursor: u64,
    pub(super) frames: Vec<(u64, String)>,
}

impl Default for WebSessionOutbox {
    fn default() -> Self {
        Self {
            epoch: uuid::Uuid::new_v4().simple().to_string(),
            next_cursor: 0,
            frames: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct PollQuery {
    pub(super) since: u64,
    pub(super) wait_ms: u64,
}

impl From<&http::Uri> for PollQuery {
    fn from(uri: &http::Uri) -> Self {
        let since = uri
            .query()
            .and_then(|q| q.split('&').find_map(|p| p.strip_prefix("since=")))
            .and_then(|raw| raw.parse::<u64>().ok())
            .unwrap_or(0);
        let wait_ms = uri
            .query()
            .and_then(|q| q.split('&').find_map(|p| p.strip_prefix("wait_ms=")))
            .and_then(|raw| raw.parse::<u64>().ok())
            .map_or(0, |ms| ms.min(MAX_LONG_POLL_MS));
        Self { since, wait_ms }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct PollPending(pub(super) bool);

impl From<(&WebSessionOutbox, u64)> for PollPending {
    fn from((outbox, since): (&WebSessionOutbox, u64)) -> Self {
        let reset = since > outbox.next_cursor
            || (since > 0
                && outbox
                    .frames
                    .first()
                    .is_some_and(|(oldest, _)| *oldest > since.saturating_add(1)));
        Self(reset || outbox.frames.iter().any(|(cursor, _)| *cursor > since))
    }
}

pub(super) struct PollResponseJson(pub(super) serde_json::Value);

impl From<(&WebSessionOutbox, u64)> for PollResponseJson {
    fn from((outbox, since): (&WebSessionOutbox, u64)) -> Self {
        let reset = since > outbox.next_cursor
            || (since > 0
                && outbox
                    .frames
                    .first()
                    .is_some_and(|(oldest, _)| *oldest > since.saturating_add(1)));
        let values: Vec<serde_json::Value> = outbox
            .frames
            .iter()
            .filter(|(cursor, _)| *cursor > since)
            .filter_map(|(_, json)| serde_json::from_str::<serde_json::Value>(json).ok())
            .collect();
        Self(serde_json::json!({
            "cursor": outbox.next_cursor,
            "epoch": outbox.epoch,
            "reset": reset,
            "frames": values,
        }))
    }
}
