#![allow(
    clippy::too_many_arguments,
    clippy::type_complexity,
    clippy::new_ret_no_self
)]

#[cfg(host)]
pub use host::{
    AgentChooseWorkspace, AgentChooseWorkspaceAtPath, AgentCreateWorktree,
    AgentCreateWorktreeOnBranch, AgentListSpaces, AgentPrepareWorktree, AgentSpaceCreate,
    AgentSpaceDelete, AgentSpaceRename, ExpandedProjectDirs, PendingProject,
    RepositoryNeedsWorktree, SpaceAttachRequest, SpaceCreateRequest, SpaceDeleteRequest,
    SpaceOfflineModeRequest, SpaceOpenPageRequest, SpacePlugin, SpaceProjectProjectionPlugin,
    SpaceProjects, SpaceRenameRequest, SpaceToolPlugin, Spaces, WorkspaceCwd,
};
pub use vmux_api::space as event;

#[cfg(host)]
#[vmux_feature::manifest("feature.ron", gen(cli))]
pub struct Feature;

pub mod model;
#[cfg(ui)]
pub mod ui;

#[cfg(host)]
mod driver;
#[cfg(host)]
mod host;
