use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{TaskWaker, UiEventPlugin, UiStatePlugin};

use vmux_tool::catalog::ProjectionSet;
use vmux_tool::state::{
    McpDraftUpdateRequest, McpRegisterRequest, ToolAdoptRequest, ToolApplyRequest,
    ToolForgetRequest, ToolImportRequest, ToolInstallRequest, ToolLinkRequest, ToolOpenRequest,
    ToolUninstallRequest, ToolUnlinkRequest, ToolUpdateRequest, ToolsConfirmExtensionRequest,
    ToolsFilterRequest, ToolsNavigateRequest, ToolsRefreshRequest, ToolsSelectRequest,
    ToolsUiState, ToolsViewModeRequest,
};
use vmux_tool::tool_inventory::InventorySet;
use vmux_tool::{ToolStore, ToolTaskSet};

mod mcp;
mod operation;

pub(crate) struct ToolHostPlugin;

impl Plugin for ToolHostPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            vmux_runner::WinitWakePlugin,
            crate::McpConnectionPlugin,
            crate::presentation::ToolPagePlugin,
            crate::open::ToolOpenPlugin,
            UiStatePlugin::<ToolsUiState>::default(),
            mcp::McpHostPlugin,
            operation::OperationHostPlugin,
        ))
        .add_plugins((
            UiEventPlugin::<ToolsRefreshRequest>::default(),
            UiEventPlugin::<ToolInstallRequest>::default(),
            UiEventPlugin::<ToolUpdateRequest>::default(),
            UiEventPlugin::<ToolUninstallRequest>::default(),
            UiEventPlugin::<ToolForgetRequest>::default(),
            UiEventPlugin::<ToolAdoptRequest>::default(),
            UiEventPlugin::<ToolLinkRequest>::default(),
            UiEventPlugin::<ToolUnlinkRequest>::default(),
            UiEventPlugin::<ToolApplyRequest>::default(),
        ))
        .add_plugins((
            UiEventPlugin::<ToolImportRequest>::default(),
            UiEventPlugin::<ToolOpenRequest>::default(),
            UiEventPlugin::<ToolsFilterRequest>::default(),
            UiEventPlugin::<ToolsViewModeRequest>::default(),
            UiEventPlugin::<ToolsSelectRequest>::default(),
            UiEventPlugin::<ToolsConfirmExtensionRequest>::default(),
            UiEventPlugin::<ToolsNavigateRequest>::default(),
            UiEventPlugin::<McpDraftUpdateRequest>::default(),
            UiEventPlugin::<McpRegisterRequest>::default(),
        ))
        .configure_sets(Update, ProjectionSet)
        .configure_sets(
            Update,
            (DrainSet::Refuse, DrainSet::Mcp, DrainSet::Operations)
                .chain()
                .after(InventorySet)
                .before(ProjectionSet),
        )
        .configure_sets(Update, DrainSet::Refuse.in_set(ToolTaskSet::Start))
        .add_systems(Update, wake.in_set(ToolTaskSet::Wake));
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum DrainSet {
    Refuse,
    Mcp,
    Operations,
}

fn wake(
    If(notification): If<Res<vmux_ecs::JobWake>>,
    mut tasks: Query<&mut TaskWaker>,
    stores: Query<&ToolStore>,
) {
    for store in &stores {
        store.execution.bind_waker(notification.0.clone());
    }
    for mut waker in &mut tasks {
        if waker.0.is_none() {
            let bound = notification.0.clone();
            bound.wake_by_ref();
            waker.0 = Some(bound);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vmux_ecs::{OperationState, PageOpenRequest};
    use vmux_tool::state::ToolProvider;
    use vmux_tool::{
        ExternalToolOperation, ToolOperationFailed, ToolOperationSpec, ToolStoreTarget,
    };

    #[test]
    fn unclaimed_external_operation_is_refused_without_a_worker() {
        let directory = tempfile::tempdir().unwrap();
        let store = ToolStore::new(directory.path(), directory.path());
        let mut app = App::new();
        app.add_plugins((
            vmux_ecs::time::TimePlugin,
            vmux_job::JobsPlugin,
            vmux_tool::ToolRuntimePlugin,
            crate::McpRegistryPlugin,
            ToolHostPlugin,
        ))
        .add_message::<PageOpenRequest>();
        let store_entity = app.world_mut().spawn(store.clone()).id();
        let operation = app
            .world_mut()
            .spawn((
                ToolStoreTarget::new(store_entity),
                ToolOperationSpec(ToolInstallRequest {
                    provider: ToolProvider::new("custom"),
                    id: "pkg".into(),
                }),
            ))
            .id();

        app.update();
        app.update();

        assert_eq!(
            app.world().get::<OperationState>(operation),
            Some(&OperationState::Failed)
        );
        assert_eq!(
            app.world()
                .get::<ToolOperationFailed>(operation)
                .map(|failure| failure.0.as_str()),
            Some("custom does not support this operation")
        );
        assert!(
            app.world()
                .get::<ExternalToolOperation>(operation)
                .is_none()
        );
        assert!(store.execution.lease().is_some());
    }

    #[test]
    fn native_tool_task_stages_form_a_valid_production_schedule() {
        let mut app = App::new();
        app.add_plugins((
            vmux_ecs::time::TimePlugin,
            vmux_job::JobsPlugin,
            vmux_tool::ToolRuntimePlugin,
            crate::McpRegistryPlugin,
            ToolHostPlugin,
        ));
        app.world_mut().schedule_scope(Update, |world, schedule| {
            schedule.initialize(world).unwrap();
        });
    }
}
