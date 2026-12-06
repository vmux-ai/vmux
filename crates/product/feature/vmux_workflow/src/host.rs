use bevy::prelude::{App, Plugin};
use bevy_cef::prelude::UiEventPlugin;
pub(crate) use session::WorkflowSession;
use vmux_feature::manifest::FeaturePlugin;
use vmux_layout::hosted_page::HostedUiPlugin;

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
            UiEventPlugin::<(
                WorkflowRefreshRequest,
                WorkflowSelectRequest,
                WorkflowSelectJobRequest,
                WorkflowRunRequest,
                WorkflowCancelRequest,
            )>::default(),
            session::SessionPlugin,
        ));
        #[cfg(ui)]
        app.add_plugins(crate::ui::WorkflowPage::plugin());
    }
}
