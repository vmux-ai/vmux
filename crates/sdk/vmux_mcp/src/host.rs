use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{TaskWaker, UiEventPlugin, UiStatePlugin};

use vmux_tool::catalog::ProjectionSet;
use vmux_tool::state::{
    AdoptRequest, ApplyRequest, ForgetRequest, ImportRequest, InstallRequest, LinkRequest,
    McpDraftUpdateRequest, McpRegisterRequest, OpenRequest, ToolsConfirmExtensionRequest,
    ToolsFilterRequest, ToolsNavigateRequest, ToolsRefreshRequest, ToolsSelectRequest,
    ToolsUiState, ToolsViewModeRequest, UninstallRequest, UnlinkRequest, UpdateRequest,
};
use vmux_tool::tool_inventory::InventorySet;
use vmux_tool::{BoundStoreWaker, Store, ToolTaskSet};

mod mcp;
mod operation;

pub(crate) struct ToolHostPlugin;

impl Plugin for ToolHostPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            vmux_ecs::WinitWakePlugin,
            crate::McpConnectionPlugin,
            crate::presentation::ToolPagePlugin,
            crate::open::ToolOpenPlugin,
            UiStatePlugin::<ToolsUiState>::default(),
            mcp::McpHostPlugin,
            operation::OperationHostPlugin,
        ))
        .add_plugins((
            UiEventPlugin::<ToolsRefreshRequest>::default(),
            UiEventPlugin::<InstallRequest>::default(),
            UiEventPlugin::<UpdateRequest>::default(),
            UiEventPlugin::<UninstallRequest>::default(),
            UiEventPlugin::<ForgetRequest>::default(),
            UiEventPlugin::<AdoptRequest>::default(),
            UiEventPlugin::<LinkRequest>::default(),
            UiEventPlugin::<UnlinkRequest>::default(),
            UiEventPlugin::<ApplyRequest>::default(),
        ))
        .add_plugins((
            UiEventPlugin::<ImportRequest>::default(),
            UiEventPlugin::<OpenRequest>::default(),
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
    stores: Query<&Store>,
) {
    for store in &stores {
        let _ = BoundStoreWaker::from((&store.execution, notification.0.clone()));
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
    use vmux_ecs::time::TimePlugin;
    use vmux_ecs::{OperationState, PageOpenRequest};
    use vmux_tool::state::Provider;
    use vmux_tool::{ExternalToolOperation, OperationFailed, OperationSpec, ToolStoreTarget};

    use super::*;

    #[test]
    fn unclaimed_external_operation_is_refused_without_a_worker() {
        let directory = tempfile::tempdir().unwrap();
        let store = Store::from((directory.path(), directory.path()));
        let mut app = App::new();
        app.add_plugins((
            TimePlugin,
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
                OperationSpec(InstallRequest {
                    provider: Provider::new("custom"),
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
                .get::<OperationFailed>(operation)
                .map(|failure| failure.0.as_str()),
            Some("custom does not support this operation")
        );
        assert!(
            app.world()
                .get::<ExternalToolOperation>(operation)
                .is_none()
        );
        assert!(vmux_tool::Lease::try_from(&store.execution).is_ok());
    }

    #[test]
    fn native_tool_task_stages_form_a_valid_production_schedule() {
        let mut app = App::new();
        app.add_plugins((
            TimePlugin,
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
