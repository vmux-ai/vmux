use bevy_app::prelude::{App, Plugin};
use vmux_ecs::UiIpcEventPlugin;
use vmux_ecs::page::HostedUiPlugin;
use vmux_manifest::manifest::ManifestPlugin;

use crate::{
    TasksCreateRequest, TasksDeleteRequest, TasksFilterCycleRequest, TasksFormCloseRequest,
    TasksFormOpenRequest, TasksFormSubmitRequest, TasksFormUpdateRequest,
    TasksLaunchSessionRequest, TasksRefreshRequest, TasksSelectRequest, TasksUpdatePriorityRequest,
    TasksUpdateStatusRequest, TasksViewModeRequest,
};

pub use undo::DeletedTask;

mod board;
mod commands;
mod sync;
mod undo;
mod view_prefs;

#[vmux_page::page]
pub struct TasksPlugin;

impl Plugin for TasksPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            ManifestPlugin::new(crate::Feature::MANIFEST),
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
            commands::CommandsPlugin,
            sync::SyncPlugin,
        ));
        #[cfg(feature = "ui")]
        app.add_plugins(crate::ui::TasksPage::plugin());
    }
}
