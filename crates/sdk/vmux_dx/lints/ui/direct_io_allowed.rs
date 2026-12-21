use std::net::TcpListener;
use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;

#[derive(Resource)]
struct AssetRoot(PathBuf);

#[derive(EntityEvent)]
struct LoadAsset {
    #[event_target]
    entity: Entity,
    name: String,
}

#[derive(SystemParam)]
struct DiskReader<'w> {
    root: Res<'w, AssetRoot>,
}

impl DiskReader<'_> {
    fn read(&self, name: &str) -> Option<Vec<u8>> {
        std::fs::metadata(self.root.0.join(name))
            .ok()
            .map(|_| Vec::new())
    }
}

fn sync_assets(reader: DiskReader, root: Res<AssetRoot>) {
    let _ = reader.read("index.css");
    let _ = std::fs::metadata(root.0.join("app.css"));
    let _ = TcpListener::bind("127.0.0.1:0");
}

fn on_load(trigger: On<LoadAsset>, root: Res<AssetRoot>) {
    let _ = std::fs::metadata(root.0.join(&trigger.event().name));
}

struct DemoPlugin;

impl Plugin for DemoPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(AssetRoot(PathBuf::new()))
            .add_observer(on_load)
            .add_systems(Update, sync_assets);
    }
}

fn main() {
    let mut app = App::new();
    app.add_plugins(DemoPlugin);
}
