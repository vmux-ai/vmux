#![allow(
    clippy::too_many_arguments,
    clippy::type_complexity,
    clippy::new_ret_no_self
)]

#[cfg(all(feature = "host", not(target_os = "ios")))]
pub use host::{
    AgentChooseWorkspace, AgentChooseWorkspaceAtPath, AgentCreateWorktree,
    AgentCreateWorktreeOnBranch, AgentListSpaces, AgentPrepareWorktree, AgentSpaceCreate,
    AgentSpaceDelete, AgentSpaceRename, ExpandedProjectDirs, LastActiveSpace, PendingProject,
    RepositoryNeedsWorktree, SpaceAttachRequest, SpaceCreateRequest, SpaceDeleteRequest,
    SpaceOfflineModeRequest, SpaceOpenPageRequest, SpacePlugin, SpaceProjectProjectionPlugin,
    SpaceProjects, SpaceRenameRequest, SpaceToolPlugin, Spaces, WorkspaceCwd,
};
#[cfg(all(feature = "host", not(target_os = "ios")))]
pub use settings::{
    ActivateSpaceProject, AssociateKnownProject, DirSource, ForgetSpaceProject, GlobalStartupUrl,
    KnownProject, KnownProjectCheckout, KnownProjectId, KnownProjectLabel, KnownProjectOrder,
    KnownProjectPath, RememberSpaceProject, RenameKnownProject, SpaceActiveProject,
    SpaceBindingCheckout, SpaceBindingOrder, SpaceBindingProject, SpaceBindingTarget, SpaceConfig,
    SpaceConfigRead, SpaceConfigWrite, SpaceKey, SpaceOverrides, SpaceProject, SpaceProjectBinding,
    SpaceProjectRecord, SpaceSetting, SpaceSettingKey, SpaceSettings, SpaceSettingsPolicyPlugin,
    SpaceSettingsPolicySet, SpaceStartupUrl, StartupDir,
};
pub use vmux_api::space as event;

#[cfg(all(feature = "host", not(target_os = "ios")))]
#[vmux_feature::manifest]
pub struct Feature;

pub mod model;
#[cfg(all(feature = "ui", any(target_os = "ios", target_os = "macos")))]
pub mod ui;

#[cfg(all(feature = "host", not(target_os = "ios")))]
mod host;
#[cfg(all(feature = "host", not(target_os = "ios")))]
mod platform;
#[cfg(all(feature = "host", not(target_os = "ios")))]
pub mod settings;
