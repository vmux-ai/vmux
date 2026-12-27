pub use crate::LeafPane;
use crate::host::zoom::PaneZoomPlugin;
pub use crate::host::zoom::Zoomed;
use arrangement::ArrangementPlugin;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_reflect::prelude::*;
use break_pane::BreakPanePlugin;
pub use break_pane::BreakPaneRequest;
use close::ClosePlugin;
pub use close::{ForcePaneClose, PendingPaneClose};
pub use command::{
    ArrangeRequest, CloseRequest, FocusRequest, OpenRequest, PaneArrangement, PaneCommandPlugin,
    ResizeRequest, ToggleZoomRequest,
};
use display_panes::DisplayPanesPlugin;
pub use display_panes::{
    DISPLAY_PANES_DURATION, DismissDisplayPanesRequest, DisplayPanesOverlay, DisplayPanesRequest,
    SelectPaneIndexRequest,
};
use focus::FocusPlugin;
pub use focus::{LastFocusedPane, PaneHoverCooldown, PendingCursorWarp};
use identity::IdentityPlugin;
pub use identity::{PaneId, SpawnCounter, SpawnSeq};
use join_pane::JoinPanePlugin;
pub use join_pane::{JoinPaneRequest, MovePaneRequest};
use moonshine_save::prelude::*;
pub use open::OpenBesideRequest;
use open::OpenPlugin;
use preset::PresetPlugin;
pub use preset::{
    ApplyLayoutPresetRequest, NextLayoutPresetRequest, PaneLayoutPreset, TabLayoutPreset,
};
use resize::ResizePlugin;
pub use resize::{
    PaneDrag, PaneSize, PaneSplitGaps, RESIZE_GRIP_MINIMUM_WIDTH, ResizeGrip, ResizeGripMasks,
};
use sync::SynchronizePanesPlugin;
pub use sync::{SynchronizePanes, ToggleSynchronizePanesRequest};
pub(crate) use tree::PaneHierarchy;
use tree::TreePlugin;
pub use tree::{
    Pane, PaneBundle, PaneSplit, PaneSplitApplied, PaneSplitBundle, PaneSplitDirection,
    PaneSplitGapsApplied, PaneSplitNode, SplitEntrance,
};

mod arrangement;
mod break_pane;
mod close;
mod command;
mod display_panes;
mod focus;
mod identity;
mod join_pane;
mod open;
mod preset;
mod resize;
mod sync;
#[cfg(test)]
mod tests;
mod tree;

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct ArrangementSet;

pub struct PanePlugin;

impl Plugin for PanePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(PaneCommandPlugin)
            .register_type::<SideSheetCardCollapsed>()
            .add_plugins((
                TreePlugin,
                IdentityPlugin,
                ArrangementPlugin,
                BreakPanePlugin,
                JoinPanePlugin,
                PresetPlugin,
                DisplayPanesPlugin,
                SynchronizePanesPlugin,
                OpenPlugin,
                PaneZoomPlugin,
                FocusPlugin,
                ResizePlugin,
                ClosePlugin,
            ));
    }
}

#[derive(Component, Reflect, Default, Clone, Copy, Debug, PartialEq, Eq)]
#[component(storage = "SparseSet")]
#[reflect(Component)]
#[type_path = "vmux_desktop::layout::pane"]
#[require(Save)]
pub struct SideSheetCardCollapsed;
