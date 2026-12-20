#![allow(
    clippy::too_many_arguments,
    clippy::type_complexity,
    clippy::new_ret_no_self
)]

#[cfg(host)]
pub use host::{
    AgentChooseWorkspace, AgentChooseWorkspaceAtPath, AgentCreateWorktree,
    AgentCreateWorktreeOnBranch, AgentListSpaces, AgentPrepareWorktree, AgentSpaceCreate,
    AgentSpaceDelete, AgentSpaceRename, ExpandedProjectDirs, LastActiveSpace, PendingProject,
    RepositoryNeedsWorktree, SpaceAttachRequest, SpaceCreateRequest, SpaceDeleteRequest,
    SpaceOfflineModeRequest, SpaceOpenPageRequest, SpacePlugin, SpaceProjectProjectionPlugin,
    SpaceProjects, SpaceRenameRequest, SpaceToolPlugin, Spaces, WorkspaceCwd,
};
#[cfg(host)]
pub use settings::{
    ActivateSpaceProject, AssociateKnownProject, DirSource, ForgetSpaceProject, GlobalStartupDir,
    GlobalStartupUrl, KnownProject, KnownProjectCheckout, KnownProjectId, KnownProjectLabel,
    KnownProjectOrder, KnownProjectPath, RememberSpaceProject, RenameKnownProject,
    SpaceActiveProject, SpaceBindingCheckout, SpaceBindingOrder, SpaceBindingProject,
    SpaceBindingTarget, SpaceConfig, SpaceConfigRead, SpaceConfigWrite, SpaceKey, SpaceOverrides,
    SpaceProject, SpaceProjectBinding, SpaceProjectRecord, SpaceSetting, SpaceSettingKey,
    SpaceSettings, SpaceSettingsPolicyPlugin, SpaceSettingsPolicySet, SpaceStartupUrl, StartupDir,
};
pub use vmux_api::space as event;

#[cfg(host)]
#[vmux_feature::manifest]
pub struct Feature;

pub mod model;
#[cfg(ui)]
pub mod ui;

#[cfg(host)]
mod driver;
#[cfg(host)]
mod host;
#[cfg(host)]
pub mod settings;
