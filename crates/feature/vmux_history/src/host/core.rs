use bevy_app::{App, Plugin};

use super::prune::HistoryPrunePlugin;
use super::spawn::HistorySpawnPlugin;

pub struct HistoryCorePlugin;

impl Plugin for HistoryCorePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((HistorySpawnPlugin, HistoryPrunePlugin));
    }
}
