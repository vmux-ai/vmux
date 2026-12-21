use bevy_app::prelude::{App, Plugin};
pub(crate) use session::WorkflowSession;
use vmux_ecs::UiIpcEventPlugin;
use vmux_ecs::page::HostedUiPlugin;
use vmux_feature::manifest::FeaturePlugin;

use crate::{
    WorkflowCancelRequest, WorkflowRefreshRequest, WorkflowRunRequest, WorkflowSelectJobRequest,
    WorkflowSelectRequest,
};

mod plan;
mod session;

#[vmux_page::page]
pub struct WorkflowPagePlugin;

impl Plugin for WorkflowPagePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            FeaturePlugin::<crate::Feature>::default(),
            HostedUiPlugin::<WorkflowSession>::new(Self::manifest()),
            UiIpcEventPlugin::<(
                WorkflowRefreshRequest,
                WorkflowSelectRequest,
                WorkflowSelectJobRequest,
                WorkflowRunRequest,
                WorkflowCancelRequest,
            )>::default(),
            session::SessionPlugin,
        ));
        #[cfg(all(feature = "ui", any(target_os = "ios", target_os = "macos")))]
        app.add_plugins(crate::ui::WorkflowPage::plugin());
    }
}
