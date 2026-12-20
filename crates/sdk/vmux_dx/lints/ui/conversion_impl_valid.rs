use std::fmt;
use std::str::FromStr;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;

#[derive(Component, Clone)]
struct WirePayload(String);

impl WirePayload {
    fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    fn from_bytes(bytes: &[u8]) -> Option<Self> {
        String::from_utf8(bytes.to_vec()).ok().map(Self)
    }

    fn with_prefix(mut self, prefix: &str) -> Self {
        self.0 = format!("{prefix}{}", self.0);
        self
    }
}

impl From<WirePayload> for String {
    fn from(value: WirePayload) -> Self {
        value.0
    }
}

impl TryFrom<&[u8]> for WirePayload {
    type Error = &'static str;

    fn try_from(bytes: &[u8]) -> Result<Self, Self::Error> {
        std::str::from_utf8(bytes)
            .map(|text| Self(text.to_owned()))
            .map_err(|_| "invalid utf8")
    }
}

impl fmt::Display for WirePayload {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl FromStr for WirePayload {
    type Err = &'static str;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        Ok(Self(input.to_owned()))
    }
}

#[derive(SystemParam)]
struct PayloadView<'w, 's> {
    items: Query<'w, 's, &'static WirePayload>,
}

impl PayloadView<'_, '_> {
    fn encode_all(&self) -> Vec<String> {
        self.items.iter().map(|item| item.0.clone()).collect()
    }
}

fn sync(view: PayloadView) {
    let _ = view.encode_all();
}

struct DemoPlugin;

impl Plugin for DemoPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, sync);
    }
}

fn main() {
    let payload = WirePayload::new("ok").with_prefix("v:");
    let _ = WirePayload::from_bytes(b"ok");
    let _ = WirePayload::try_from(&b"ok"[..]);
    let _ = payload.to_string();
    let _ = "ok".parse::<WirePayload>();
    let _ = String::from(payload);
    let mut app = App::new();
    app.add_plugins(DemoPlugin);
}
