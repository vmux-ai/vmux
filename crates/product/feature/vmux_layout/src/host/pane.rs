pub use crate::LeafPane;
use crate::host::command::LayoutRequestSet;
use crate::host::swap::SwapSiblings;
use crate::host::zoom::PaneZoomPlugin;
pub use crate::host::zoom::Zoomed;
use crate::stack::{ActiveTabParam, LayoutFocus};
use arrangement::PaneTree;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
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
use vmux_store::Save;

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
            .add_message::<ArrangeRequest>()
            .add_systems(
                Update,
                arrange_from_commands
                    .in_set(LayoutRequestSet::Handle)
                    .in_set(ArrangementSet),
            )
            .register_type::<SideSheetCardCollapsed>()
            .add_plugins((
                TreePlugin,
                IdentityPlugin,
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

fn arrange_from_commands(
    mut reader: PopulatedMessageReader<ArrangeRequest>,
    active_tab: ActiveTabParam,
    focus: LayoutFocus,
    mut tree: PaneTree,
) {
    for request in reader.read() {
        let arrangement = request.0;
        let tab = active_tab.get();
        let (_, Some(active), _) = focus.resolve(tab) else {
            continue;
        };

        match arrangement {
            PaneArrangement::SwapPrevious | PaneArrangement::SwapNext => {
                let Ok(parent) = tree.parents.get(active).map(Relationship::get) else {
                    continue;
                };
                if !tree.splits.contains(parent) {
                    continue;
                }
                let Ok(children) = tree.children.get(parent) else {
                    continue;
                };
                let pane_positions: Vec<usize> = children
                    .iter()
                    .enumerate()
                    .filter(|(_, entity)| {
                        tree.leaves.contains(*entity) || tree.splits.contains(*entity)
                    })
                    .map(|(index, _)| index)
                    .collect();
                let Some(active_index) = pane_positions
                    .iter()
                    .position(|&position| children[position] == active)
                else {
                    continue;
                };
                let pair = if arrangement == PaneArrangement::SwapPrevious {
                    active_index
                        .checked_sub(1)
                        .map(|previous| (active_index, previous))
                } else {
                    (active_index + 1 < pane_positions.len())
                        .then(|| (active_index, active_index + 1))
                };
                if let Some((a, b)) = pair {
                    tree.commands.queue(SwapSiblings {
                        parent,
                        kind_positions: pane_positions,
                        a,
                        b,
                    });
                }
            }
            PaneArrangement::RotateForward | PaneArrangement::RotateBackward => {
                let Some(tab) = tab else {
                    continue;
                };
                tree.rotate(tab, arrangement == PaneArrangement::RotateForward);
            }
            PaneArrangement::MirrorAuto
            | PaneArrangement::MirrorHorizontal
            | PaneArrangement::MirrorVertical => {
                let Some(tab) = tab else {
                    continue;
                };
                let direction = match arrangement {
                    PaneArrangement::MirrorHorizontal => Some(PaneSplitDirection::Row),
                    PaneArrangement::MirrorVertical => Some(PaneSplitDirection::Column),
                    _ => None,
                };
                tree.mirror(tab, direction);
            }
        }
    }
}
