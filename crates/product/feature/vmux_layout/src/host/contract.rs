use bevy_app::prelude::*;
use vmux_contract::NewTabRequest;

use crate::active_pane::ActivatePane;
use crate::apply::{
    LayoutApplyCancelRequest, LayoutApplyRequest, LayoutApplyResponse, LayoutSnapshotRequest,
    LayoutSnapshotResponse,
};
use crate::pane::OpenBesideRequest;
use crate::stack::CloseStackRequest;
use crate::worktree::TabDirectoryObserved;
use crate::{
    BrowserGoBackRequest, BrowserGoForwardRequest, BrowserNavigateRequest,
    ContributedCommandChosen, LauncherDismissRequest, OpenInNewStackRequest,
};

pub struct LayoutContractPlugin;

impl Plugin for LayoutContractPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<LauncherDismissRequest>()
            .add_message::<ActivatePane>()
            .add_message::<BrowserGoBackRequest>()
            .add_message::<BrowserGoForwardRequest>()
            .add_message::<BrowserNavigateRequest>()
            .add_message::<CloseStackRequest>()
            .add_message::<ContributedCommandChosen>()
            .add_message::<LayoutApplyCancelRequest>()
            .add_message::<LayoutApplyRequest>()
            .add_message::<LayoutApplyResponse>()
            .add_message::<LayoutSnapshotRequest>()
            .add_message::<LayoutSnapshotResponse>()
            .add_message::<NewTabRequest>()
            .add_message::<OpenBesideRequest>()
            .add_message::<OpenInNewStackRequest>()
            .add_message::<TabDirectoryObserved>();
    }

    fn is_unique(&self) -> bool {
        false
    }
}
