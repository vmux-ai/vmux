use std::marker::PhantomData;

pub use actions::PromptDispatchRequest;
use bevy_app::prelude::{App, Plugin, Update};
use bevy_ecs::prelude::{
    If, IntoScheduleConfigs, MessageWriter, Query, Resource, Single, SystemSet, With,
};
pub use session::Session;
use vmux_ecs::{
    FrameSchedulePlugin, FrameSet, PageHydration, PageHydrationCompleted, PageHydrationSet,
    PageHydrationState,
};
use vmux_inspect::InspectProbeUpdateSet;

use crate::{
    EntitiesLoadMoreRequest, FilterRequest, LoadSnapshotFileRequest, MutateComponentRequest,
    MutationUnlockRequest, OpenSourceRequest, PromptRequest, RefreshRequest,
    RollbackMutationRequest, SelectEntityRequest, SelectPluginRequest, SelectResourceRequest,
    SelectRuntimeRequest, SelectSectionRequest, SelectTraceRequest, SelectViewRequest,
    SnapshotCaptureRequest, SnapshotDeleteRequest, SnapshotDiffRequest, SnapshotPinRequest,
    ToggleSidebarRequest, TraceClearRequest, TraceFilterRequest, TraceLoadMoreRequest,
    TraceStreamFollowRequest, TraceStreamLevelRequest, TraceStreamModeRequest, TraceToggleRequest,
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
#[cfg(feature = "tool")]
mod tool;
mod trace;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum InspectorStage {
    Handle,
    Sync,
}

#[derive(Resource, Default)]
pub(super) struct InspectCorrelationSeq(pub(super) u64);

pub struct InspectorPlugin;

impl Plugin for InspectorPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(FrameSchedulePlugin)
            .init_resource::<InspectCorrelationSeq>()
            .add_message::<PageHydrationCompleted<InspectorPlugin>>()
            .add_message::<SelectViewRequest>()
            .add_message::<SelectSectionRequest>()
            .add_message::<FilterRequest>()
            .add_message::<SelectPluginRequest>()
            .add_message::<SelectEntityRequest>()
            .add_message::<SelectResourceRequest>()
            .add_message::<RefreshRequest>()
            .add_message::<SnapshotCaptureRequest>()
            .add_message::<SnapshotDeleteRequest>()
            .add_message::<SnapshotPinRequest>()
            .add_message::<SnapshotDiffRequest>()
            .add_message::<OpenSourceRequest>()
            .add_message::<PromptRequest>()
            .add_message::<SelectRuntimeRequest>()
            .add_message::<TraceToggleRequest>()
            .add_message::<TraceClearRequest>()
            .add_message::<TraceFilterRequest>()
            .add_message::<SelectTraceRequest>()
            .add_message::<TraceLoadMoreRequest>()
            .add_message::<EntitiesLoadMoreRequest>()
            .add_message::<LoadSnapshotFileRequest>()
            .add_message::<ToggleSidebarRequest>()
            .add_message::<TraceStreamModeRequest>()
            .add_message::<TraceStreamFollowRequest>()
            .add_message::<TraceStreamLevelRequest>()
            .add_message::<MutationUnlockRequest>()
            .add_message::<MutateComponentRequest>()
            .add_message::<RollbackMutationRequest>()
            .configure_sets(
                Update,
                (
                    InspectorStage::Handle
                        .in_set(FrameSet::Command)
                        .before(InspectProbeUpdateSet),
                    InspectorStage::Sync.in_set(FrameSet::Sync),
                )
                    .chain(),
            )
            .add_plugins((
                session::SessionPlugin,
                trace::TraceHostPlugin,
                service_bridge::ServiceInspectPlugin,
                socket_bridge::SocketInspectPlugin,
                mutation::MutationHostPlugin,
                snapshot::SnapshotPlugin,
                actions::ActionsPlugin,
            ))
            .add_systems(Update, hydrate.in_set(PageHydrationSet::Hydrate));
        #[cfg(feature = "tool")]
        app.add_plugins(tool::InspectToolPlugin);
    }
}

fn hydrate(
    sessions: Query<(), With<Session>>,
    If(mut hydration): If<Single<&mut PageHydration<InspectorPlugin>>>,
    mut completed: MessageWriter<PageHydrationCompleted<InspectorPlugin>>,
) {
    match hydration.state {
        PageHydrationState::Dormant if !sessions.is_empty() => {
            hydration.state = PageHydrationState::Active;
        }
        PageHydrationState::Hydrating => {
            completed.write(PageHydrationCompleted {
                marker: PhantomData,
            });
        }
        _ => {}
    }
}
