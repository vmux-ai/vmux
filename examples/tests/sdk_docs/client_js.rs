use std::net::SocketAddr;

use vmux_sdk::prelude::*;

use crate::todo::TodoPlugin;

pub fn main() {
    let addr: SocketAddr = "127.0.0.1:3030".parse().unwrap();
    App::new()
        .add_plugins((
            ServerPlugins,
            UiHttpBridgePlugin::bind(addr).title("Todo"),
            TodoPlugin,
        ))
        .run();
}
