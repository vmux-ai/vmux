use bevy_app::prelude::{App, Plugin};
use vmux_ecs::UiIpcEventPlugin;
use vmux_ecs::page::HostedUiPlugin;
use vmux_feature::manifest::FeaturePlugin;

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
            UiIpcEventPlugin::<(
                TasksRefreshRequest,
                TasksViewModeRequest,
                TasksSelectRequest,
                TasksFilterCycleRequest,
                TasksCreateRequest,
                TasksUpdateStatusRequest,
                TasksUpdatePriorityRequest,
            )>::default(),
            UiIpcEventPlugin::<(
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
        #[cfg(all(feature = "ui", any(target_os = "ios", target_os = "macos")))]
        app.add_plugins(crate::ui::TasksPage::plugin());
    }
}
