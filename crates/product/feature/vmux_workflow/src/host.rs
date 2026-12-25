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
pub(crate) mod runner;
mod session;

#[vmux_page::page]
pub struct WorkflowPagePlugin;

impl Plugin for WorkflowPagePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            FeaturePlugin::new(crate::Feature::MANIFEST),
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
        #[cfg(feature = "ui")]
        app.add_plugins(crate::ui::WorkflowPage::plugin());
    }
}
