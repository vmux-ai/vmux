use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;

struct WirePayload(String);

impl WirePayload {
    fn encode(&self) -> Vec<u8> {
        self.0.as_bytes().to_vec()
    }

    fn decode(bytes: &[u8]) -> Option<Self> {
        String::from_utf8(bytes.to_vec()).ok().map(Self)
    }

    fn into_string(self) -> String {
        self.0
    }

    fn to_header(&self) -> String {
        format!("x-payload: {}", self.0)
    }
}

struct DisposableEncoder<'a>(&'a WirePayload);

impl DisposableEncoder<'_> {
    fn encode_prefixed(&self) -> Vec<u8> {
        format!("vmux:{}", self.0.0).into_bytes()
    }
}

#[derive(Resource, Default)]
struct Holder(Option<WirePayload>);

fn sync(mut holder: ResMut<Holder>) {
    if let Some(payload) = holder.0.take() {
        let _ = payload.encode();
        let _ = payload.to_header();
        let _ = DisposableEncoder(&payload).encode_prefixed();
        let _ = payload.into_string();
    }
    holder.0 = WirePayload::decode(b"ok");
}

struct DemoPlugin;

impl Plugin for DemoPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Holder>().add_systems(Update, sync);
    }
}

fn main() {
    let mut app = App::new();
    app.add_plugins(DemoPlugin);
}
