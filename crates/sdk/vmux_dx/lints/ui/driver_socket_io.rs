use std::net::{TcpListener, TcpStream, UdpSocket};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;

#[derive(Component)]
struct StreamComponent;

impl StreamComponent {
    fn listen(&self) -> Option<TcpListener> {
        TcpListener::bind("127.0.0.1:0").ok()
    }
}

struct InlineSocketBridge;

impl InlineSocketBridge {
    fn connect() -> Option<TcpStream> {
        TcpStream::connect("127.0.0.1:1").ok()
    }

    fn bind_udp() -> Option<UdpSocket> {
        UdpSocket::bind("127.0.0.1:0").ok()
    }
}

fn poll(streams: Query<&StreamComponent>) {
    for stream in &streams {
        let _ = stream.listen();
        let _ = InlineSocketBridge::connect();
        let _ = InlineSocketBridge::bind_udp();
    }
}

struct SocketPlugin;

impl Plugin for SocketPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, poll);
    }
}

fn main() {
    let mut app = App::new();
    app.add_plugins(SocketPlugin);
}
