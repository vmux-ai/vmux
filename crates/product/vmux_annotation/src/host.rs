#[cfg(test)]
use std::path::PathBuf;

use bevy_app::prelude::{App, Plugin, Update};
use bevy_ecs::prelude::{IntoScheduleConfigs, SystemSet};
use bevy_ecs::schedule::ApplyDeferred;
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
use vmux_manifest::manifest::ManifestPlugin;
use vmux_page::LayoutOverlayPlugin;

pub use capture::AnnotationViewportInset;
pub use store::ActiveAnnotationSpace;
pub use tool::AnnotationToolPlugin;

mod capture;
mod capture_tool;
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
        .add_plugins(LayoutOverlayPlugin::new(
            "annotation",
            crate::ui::AnnotationOverlaySlot,
        ))
        .add_systems(
            Update,
            ApplyDeferred
                .after(AnnotationSet::Sync)
                .before(AnnotationSet::Persist),
        )
        .add_plugins((
            ManifestPlugin::new(crate::Feature::MANIFEST),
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

#[cfg(test)]
pub(super) fn test_app_at(root: PathBuf, space: &str) -> App {
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        vmux_test::TestCorePlugins,
        vmux_manifest::RegistryPlugin,
        AnnotationPlugin,
    ));
    app.world_mut()
        .query::<&mut store::AnnotationState>()
        .single_mut(app.world_mut())
        .unwrap()
        .store_root = Some(root);
    app.world_mut()
        .query::<&mut ActiveAnnotationSpace>()
        .single_mut(app.world_mut())
        .unwrap()
        .0 = space.to_string();
    app
}

#[cfg(test)]
pub(super) fn test_app(prefix: &str, space: &str) -> (App, vmux_test::TempDir) {
    let dir = vmux_test::TempDir::new(prefix).unwrap();
    let app = test_app_at(dir.path().to_path_buf(), space);
    (app, dir)
}
