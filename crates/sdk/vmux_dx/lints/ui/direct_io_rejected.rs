use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;

#[derive(Resource)]
struct AssetConfig(PathBuf);

impl AssetConfig {
    fn read(&self, name: &str) -> Option<Vec<u8>> {
        std::fs::metadata(self.0.join(name)).ok().map(|_| Vec::new())
    }
}

#[derive(Component)]
struct AssetPath(PathBuf);

impl AssetPath {
    fn read(&self, name: &str) -> Option<Vec<u8>> {
        std::fs::metadata(self.0.join(name)).ok().map(|_| Vec::new())
    }
}

struct DomainHelper {
    root: PathBuf,
}

impl DomainHelper {
    fn read(&self, name: &str) -> Option<Vec<u8>> {
        std::fs::metadata(self.root.join(name)).ok().map(|_| Vec::new())
    }
}

fn unregistered_free_read(path: &std::path::Path) -> Option<Vec<u8>> {
    std::fs::metadata(path).ok().map(|_| Vec::new())
}

fn use_assets(config: Res<AssetConfig>, paths: Query<&AssetPath>) {
    let _ = config.read("index.css");
    let _ = unregistered_free_read(&config.0);
    for path in &paths {
        let _ = path.read("index.css");
        let helper = DomainHelper {
            root: path.0.clone(),
        };
        let _ = helper.read("index.css");
    }
}

pub struct DemoPlugin;

impl Plugin for DemoPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(AssetConfig(PathBuf::new()))
            .add_systems(Update, use_assets);
    }
}

fn main() {
    let mut app = App::new();
    app.add_plugins(DemoPlugin);
}
