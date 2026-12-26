use bevy_app::{App, Plugin};

use bin_host_emit::BinHostEmitPlugin;
pub use bin_host_emit::*;
use dom_snapshot::DomSnapshotPlugin;
pub use dom_snapshot::*;
use history_swipe::HistorySwipeIpcPlugin;
pub use history_swipe::*;
use host_emit::HostEmitPlugin;
pub use host_emit::*;
pub use js_emit::*;
use js_raw::IpcRawEventPlugin;
pub use js_raw::*;
use ui_event::BinIpcRawEventPlugin;
pub use ui_event::*;

mod bin_host_emit;
mod dom_snapshot;
mod history_swipe;
mod host_emit;
mod js_emit;
mod js_raw;
mod ui_event;

pub struct IpcPlugin;

impl Plugin for IpcPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            IpcRawEventPlugin,
            HistorySwipeIpcPlugin,
            HostEmitPlugin,
            BinHostEmitPlugin,
            BinIpcRawEventPlugin,
            DomSnapshotPlugin,
        ));
    }
}
