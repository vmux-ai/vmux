use bevy_app::prelude::{App, Plugin};
use bevy_ecs::prelude::Resource;
pub(crate) use session::InspectorSession;
use vmux_ecs::UiIpcEventPlugin;
use vmux_ecs::page::HostedUiPlugin;
use vmux_manifest::manifest::ManifestPlugin;

use crate::{
    InspectorAgentActionRequest, InspectorEntitiesLoadMoreRequest, InspectorFilterRequest,
    InspectorLoadSnapshotFileRequest, InspectorOpenSourceRequest, InspectorRefreshRequest,
    InspectorSelectEntityRequest, InspectorSelectPluginRequest, InspectorSelectResourceRequest,
    InspectorSelectRuntimeRequest, InspectorSelectSectionRequest, InspectorSelectTraceRequest,
    InspectorSelectViewRequest, InspectorSnapshotCaptureRequest, InspectorSnapshotDeleteRequest,
    InspectorSnapshotDiffRequest, InspectorSnapshotPinRequest, InspectorToggleSidebarRequest,
    InspectorTraceClearRequest, InspectorTraceFilterRequest, InspectorTraceLoadMoreRequest,
    InspectorTraceStreamFollowRequest, InspectorTraceStreamLevelRequest,
    InspectorTraceStreamModeRequest, InspectorTraceToggleRequest,
};
#[cfg(debug_assertions)]
use crate::{
    InspectorMutateComponentRequest, InspectorMutationUnlockRequest,
    InspectorRollbackMutationRequest,
};

mod actions;
mod mutation;
mod offline_snapshot;
mod projection;
mod service_bridge;
mod session;
mod snapshot;
mod socket_bridge;
mod socket_jobs;
#[cfg(test)]
mod tests;
mod tool;
mod trace;

#[derive(Resource, Default)]
pub(super) struct InspectCorrelationSeq(pub(super) u64);

#[vmux_page::page]
pub struct InspectorPlugin;

impl Plugin for InspectorPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<InspectCorrelationSeq>().add_plugins((
            ManifestPlugin::new(crate::Feature::MANIFEST),
            HostedUiPlugin::<InspectorSession>::new(Self::manifest()),
            UiIpcEventPlugin::<(
                InspectorSelectViewRequest,
                InspectorSelectSectionRequest,
                InspectorFilterRequest,
                InspectorSelectPluginRequest,
                InspectorSelectEntityRequest,
                InspectorSelectResourceRequest,
                InspectorRefreshRequest,
            )>::default(),
            UiIpcEventPlugin::<(
                InspectorSnapshotCaptureRequest,
                InspectorSnapshotDeleteRequest,
                InspectorSnapshotPinRequest,
                InspectorSnapshotDiffRequest,
                InspectorOpenSourceRequest,
                InspectorAgentActionRequest,
                InspectorSelectRuntimeRequest,
            )>::default(),
            UiIpcEventPlugin::<(
                InspectorTraceToggleRequest,
                InspectorTraceClearRequest,
                InspectorTraceFilterRequest,
                InspectorSelectTraceRequest,
                InspectorTraceLoadMoreRequest,
                InspectorEntitiesLoadMoreRequest,
                InspectorLoadSnapshotFileRequest,
            )>::default(),
            UiIpcEventPlugin::<(
                InspectorToggleSidebarRequest,
                InspectorTraceStreamModeRequest,
                InspectorTraceStreamFollowRequest,
                InspectorTraceStreamLevelRequest,
            )>::default(),
            session::SessionPlugin,
            trace::TraceHostPlugin,
            service_bridge::ServiceInspectPlugin,
            socket_bridge::SocketInspectPlugin,
            mutation::MutationHostPlugin,
            snapshot::SnapshotPlugin,
            actions::ActionsPlugin,
            tool::InspectToolPlugin,
        ));
        #[cfg(debug_assertions)]
        app.add_plugins(UiIpcEventPlugin::<(
            InspectorMutationUnlockRequest,
            InspectorMutateComponentRequest,
            InspectorRollbackMutationRequest,
        )>::default());
        #[cfg(feature = "ui")]
        app.add_plugins(crate::ui::InspectorPage::plugin());
    }
}
