use std::marker::PhantomData;

use bevy_app::prelude::{App, Plugin, Update};
use bevy_ecs::prelude::{IntoScheduleConfigs, MessageWriter, Query, Resource, Single, With};
pub(crate) use session::InspectorSession;
use vmux_ecs::page::{HostedUiPlugin, PageHydrationPlugin};
use vmux_ecs::{
    PageHydration, PageHydrationCompleted, PageHydrationSet, PageHydrationState, UiIpcEventPlugin,
};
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
        app.init_resource::<InspectCorrelationSeq>()
            .add_plugins((
                ManifestPlugin::new(crate::Feature::MANIFEST),
                HostedUiPlugin::<InspectorSession>::new(Self::manifest()),
                PageHydrationPlugin::<InspectorPlugin>::from((
                    Self::manifest().url,
                    Self::manifest().owns_subtree,
                )),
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
            ))
            .add_plugins((
                crate::flags::FlagToolPlugin,
                crate::flags::SettingsFlagsPlugin,
            ));
        #[cfg(feature = "feature-flags")]
        if app.is_plugin_added::<vmux_flag::RuntimePlugin>() {
            app.add_plugins(crate::feature_flags::FeaturePagePlugin);
        }
        #[cfg(debug_assertions)]
        app.add_plugins(UiIpcEventPlugin::<(
            InspectorMutationUnlockRequest,
            InspectorMutateComponentRequest,
            InspectorRollbackMutationRequest,
        )>::default());
        #[cfg(feature = "ui")]
        app.add_plugins(crate::ui::InspectorPage::plugin());
        app.add_systems(Update, hydrate.in_set(PageHydrationSet::Hydrate));
    }
}

fn hydrate(
    sessions: Query<(), With<InspectorSession>>,
    mut hydration: Single<&mut PageHydration<InspectorPlugin>>,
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
