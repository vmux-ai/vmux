#[cfg(feature = "host")]
pub use host::{
    AgentChooseWorkspace, AgentChooseWorkspaceAtPath, AgentCreateWorktree,
    AgentCreateWorktreeOnBranch, AgentListSpaces, AgentPrepareWorktree, AgentSpaceCreate,
    AgentSpaceDelete, AgentSpaceRename, ExpandedProjectDirs, LastActiveSpace, PendingProject,
    RepositoryNeedsWorktree, SpaceAttachRequest, SpaceCreateRequest, SpaceDeleteRequest,
    SpaceOfflineModeRequest, SpaceOpenPageRequest, SpacePlugin, SpaceProjectProjectionPlugin,
    SpaceRenameRequest, SpaceToolPlugin, Spaces, WorkspaceCwd,
};
#[cfg(feature = "host")]
pub use settings::{
    ActivateSpaceProject, AssociateKnownProject, DirSource, ForgetSpaceProject, GlobalStartupUrl,
    KnownProject, KnownProjectCheckout, KnownProjectId, KnownProjectLabel, KnownProjectOrder,
    KnownProjectPath, RememberSpaceProject, RenameKnownProject, SpaceActiveProject,
    SpaceBindingCheckout, SpaceBindingOrder, SpaceBindingProject, SpaceBindingTarget, SpaceConfig,
    SpaceKey, SpaceOverrides, SpaceProject, SpaceProjectBinding, SpaceProjectRecord, SpaceSetting,
    SpaceSettingKey, SpaceSettingsPolicyPlugin, SpaceSettingsPolicySet, SpaceStartupUrl,
    StartupDir,
};
pub use vmux_api::space as event;

#[cfg(feature = "host")]
#[vmux_manifest::manifest]
pub struct Feature;

pub mod model;
#[cfg(feature = "ui")]
pub mod ui;

#[cfg(feature = "host")]
mod host;
#[cfg(feature = "host")]
mod platform;
#[cfg(feature = "host")]
pub mod settings;
