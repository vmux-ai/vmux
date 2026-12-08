use bevy::prelude::{App, Plugin};
use bevy_cef::prelude::UiEventPlugin;
use vmux_feature::manifest::FeaturePlugin;
use vmux_layout::hosted_page::HostedUiPlugin;

use crate::{
    TasksCreateRequest, TasksDeleteRequest, TasksFilterCycleRequest, TasksFormCloseRequest,
    TasksFormOpenRequest, TasksFormSubmitRequest, TasksFormUpdateRequest,
    TasksLaunchSessionRequest, TasksRefreshRequest, TasksSelectRequest, TasksUpdatePriorityRequest,
    TasksUpdateStatusRequest, TasksViewModeRequest,
};

mod board;
mod sync;

#[vmux_page::page]
pub struct TasksPagePlugin;

impl Plugin for TasksPagePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            FeaturePlugin::<crate::Feature>::default(),
            HostedUiPlugin::<board::TasksBoard>::new(Self::manifest()),
            UiEventPlugin::<(
                TasksRefreshRequest,
                TasksViewModeRequest,
                TasksSelectRequest,
                TasksFilterCycleRequest,
                TasksCreateRequest,
                TasksUpdateStatusRequest,
                TasksUpdatePriorityRequest,
            )>::default(),
            UiEventPlugin::<(
                TasksFormOpenRequest,
                TasksFormUpdateRequest,
                TasksFormCloseRequest,
                TasksFormSubmitRequest,
                TasksDeleteRequest,
                TasksLaunchSessionRequest,
            )>::default(),
            board::BoardPlugin,
            sync::SyncPlugin,
        ));
        #[cfg(ui)]
        app.add_plugins(crate::ui::TasksPage::plugin());
    }
}
