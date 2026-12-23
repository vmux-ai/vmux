pub use agent::{
    AgentChooseWorkspace, AgentChooseWorkspaceAtPath, AgentCreateWorktree,
    AgentCreateWorktreeOnBranch, AgentListSpaces, AgentPrepareWorktree, AgentSpaceCreate,
    AgentSpaceDelete, AgentSpaceRename,
};
pub use cwd::WorkspaceCwd;
pub use plugin::{LastActiveSpace, SpacePlugin};
pub use project::{ExpandedProjectDirs, SpaceProjects};
pub use project_projection::SpaceProjectProjectionPlugin;
pub use spaces::Spaces;
pub use tool::SpaceToolPlugin;
pub use vmux_api::space::{
    SpaceAttachRequest, SpaceCreateRequest, SpaceDeleteRequest, SpaceOfflineModeRequest,
    SpaceOpenPageRequest, SpaceRenameRequest,
};
pub use workspace::{PendingProject, RepositoryNeedsWorktree};

mod agent;
mod agent_workspace;
mod cli;
mod composer;
mod cwd;
mod identity;
mod key;
mod plugin;
mod project;
mod project_projection;
mod restored;
mod snapshot_updater;
mod spaces;
mod store;
mod tool;
mod workspace;

#[cfg(test)]
mod tests {
    use bevy_ecs::component::StorageType;
    use bevy_ecs::prelude::*;

    fn assert_sparse_set<T: Component>(world: &mut World) {
        let id = world.register_component::<T>();
        assert_eq!(
            world.components().get_info(id).unwrap().storage_type(),
            StorageType::SparseSet,
            "expected {} to use StorageType::SparseSet",
            std::any::type_name::<T>(),
        );
    }

    #[test]
    fn transient_marker_components_use_sparse_set_storage() {
        let mut world = World::new();

        assert_sparse_set::<super::PendingProject>(&mut world);
        assert_sparse_set::<super::RepositoryNeedsWorktree>(&mut world);
    }
}
