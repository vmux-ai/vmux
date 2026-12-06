use bevy::prelude::{App, Plugin};
use bevy_cef::prelude::UiEventPlugin;
pub(crate) use session::InspectorSession;
use vmux_feature::manifest::FeaturePlugin;
use vmux_layout::hosted_page::HostedUiPlugin;

use crate::{
    InspectorAgentActionRequest, InspectorFilterRequest, InspectorOpenSourceRequest,
    InspectorRefreshRequest, InspectorSelectEntityRequest, InspectorSelectPluginRequest,
    InspectorSelectResourceRequest, InspectorSelectSectionRequest, InspectorSelectViewRequest,
    InspectorSnapshotCaptureRequest, InspectorSnapshotDeleteRequest, InspectorSnapshotDiffRequest,
    InspectorSnapshotPinRequest,
};

mod actions;
mod session;
mod snapshot;
#[cfg(test)]
mod tests;
mod tool;

#[vmux_page::page]
pub struct InspectorPlugin;

impl Plugin for InspectorPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            FeaturePlugin::<crate::Feature>::default(),
            HostedUiPlugin::<InspectorSession>::new(Self::manifest()),
            UiEventPlugin::<(
                InspectorSelectViewRequest,
                InspectorSelectSectionRequest,
                InspectorFilterRequest,
                InspectorSelectPluginRequest,
                InspectorSelectEntityRequest,
                InspectorSelectResourceRequest,
                InspectorRefreshRequest,
            )>::default(),
            UiEventPlugin::<(
                InspectorSnapshotCaptureRequest,
                InspectorSnapshotDeleteRequest,
                InspectorSnapshotPinRequest,
                InspectorSnapshotDiffRequest,
                InspectorOpenSourceRequest,
                InspectorAgentActionRequest,
            )>::default(),
            session::SessionPlugin,
            snapshot::SnapshotPlugin,
            actions::ActionsPlugin,
            tool::InspectToolPlugin,
        ));
        #[cfg(ui)]
        app.add_plugins(crate::ui::InspectorPage::plugin());
    }
}
