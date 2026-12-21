use bevy_app::prelude::{App, Plugin, PreStartup, Update};
use bevy_ecs::prelude::{Commands, IntoScheduleConfigs, SystemSet};
use vmux_api::annotation::{
    AnnotationClearResolvedRequest, AnnotationCreateRequest, AnnotationDeleteRequest,
    AnnotationDispatchSessionRequest, AnnotationDraftBodyRequest, AnnotationDraftCancelRequest,
    AnnotationDraftCommitRequest, AnnotationDraftOpenRequest, AnnotationDragEndRequest,
    AnnotationDragStartRequest, AnnotationHoverClearRequest, AnnotationJumpRequest,
    AnnotationModeToggleRequest, AnnotationPointerMoveRequest, AnnotationQuickNoteBodyRequest,
    AnnotationReconcileRequest, AnnotationStatusRequest, AnnotationTrayToggleRequest,
    AnnotationUiState, AnnotationUpdateRequest,
};
use vmux_ecs::{UiIpcEventPlugin, UiStatePlugin};
use vmux_feature::manifest::FeaturePlugin;

pub use capture::AnnotationViewportInset;
pub use store::ActiveAnnotationSpace;
pub use tool::AnnotationToolPlugin;

mod capture;
mod dispatch;
mod enrich;
mod intake;
mod reconcile;
mod store;
mod tool;

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum AnnotationSet {
    Sync,
    Persist,
    Project,
}

pub struct AnnotationPlugin;

impl Plugin for AnnotationPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (
                AnnotationSet::Sync.after(vmux_ecs::UiIpcSet::Dispatch),
                AnnotationSet::Persist,
                AnnotationSet::Project,
            )
                .chain(),
        )
        .add_systems(PreStartup, register_overlay)
        .add_systems(
            Update,
            bevy_ecs::schedule::ApplyDeferred
                .after(AnnotationSet::Sync)
                .before(AnnotationSet::Persist),
        )
        .add_plugins((
            FeaturePlugin::<crate::Feature>::default(),
            UiStatePlugin::<AnnotationUiState>::default(),
            UiIpcEventPlugin::<(
                AnnotationModeToggleRequest,
                AnnotationTrayToggleRequest,
                AnnotationDragStartRequest,
                AnnotationPointerMoveRequest,
                AnnotationHoverClearRequest,
                AnnotationDragEndRequest,
                AnnotationDraftOpenRequest,
                AnnotationDraftBodyRequest,
                AnnotationDraftCommitRequest,
                AnnotationDraftCancelRequest,
            )>::default(),
            UiIpcEventPlugin::<(
                AnnotationQuickNoteBodyRequest,
                AnnotationCreateRequest,
                AnnotationUpdateRequest,
                AnnotationStatusRequest,
                AnnotationDeleteRequest,
                AnnotationJumpRequest,
                AnnotationClearResolvedRequest,
                AnnotationDispatchSessionRequest,
                AnnotationReconcileRequest,
            )>::default(),
            store::StorePlugin,
            capture::CapturePlugin,
            enrich::EnrichPlugin,
            reconcile::ReconcilePlugin,
            intake::IntakePlugin,
            dispatch::DispatchPlugin,
            AnnotationToolPlugin,
        ));
    }
}

fn register_overlay(mut commands: Commands) {
    commands.spawn(vmux_page::RegisteredLayoutOverlay {
        id: "annotation",
        render: crate::ui::AnnotationOverlaySlot,
    });
}
