use std::fmt;
use std::path::Path;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_profile::mcp_credentials::{McpCredentialAccess, McpCredentialStorage};

pub use crate::{ProfileId, ProfileLabel};
pub use bootstrap::ProfileBootstrapSpec;
pub use migration::{MigrationRefusal, ProfileMigrationComplete, ProfileMigrationSpec};
pub use vmux_profile::*;

mod bootstrap;
mod migration;

pub struct ProfilePlugin;

impl Plugin for ProfilePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<ProfileSwitchRequested>()
            .add_plugins((migration::MigrationPlugin, bootstrap::BootstrapPlugin));
    }
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct ProfileSwitchRequested {
    pub profile_id: String,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct ActiveProfile(pub Profile);

#[derive(Component, Clone, Debug)]
pub struct ProfileDirectories(pub ProfilePaths);

#[derive(Component, Clone, Debug)]
pub struct McpCredentials {
    pub access: McpCredentialAccess,
    pub storage: McpCredentialStorage,
}

#[derive(bevy_ecs::query::QueryData)]
pub struct ActiveProfileQuery {
    pub entity: Entity,
    pub profile: &'static ActiveProfile,
    pub name: &'static Name,
    pub directories: &'static ProfileDirectories,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProjectsRootError {
    Unavailable(String),
    Uninitialized,
}

impl fmt::Display for ProjectsRootError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable(detail) => formatter.write_str(detail),
            Self::Uninitialized => formatter.write_str("projects directory is not initialized"),
        }
    }
}

impl std::error::Error for ProjectsRootError {}

#[derive(Component, Clone, Debug)]
pub struct ProjectsRoot(pub ProjectsDirectory);

#[derive(Component, Clone, Debug)]
pub(super) struct ProjectsRootFailure(pub(super) String);

#[derive(SystemParam)]
pub struct Projects<'w, 's> {
    roots: Query<'w, 's, &'static ProjectsRoot>,
    failures: Query<'w, 's, &'static ProjectsRootFailure>,
}

impl Projects<'_, '_> {
    pub fn path(&self) -> Result<&Path, ProjectsRootError> {
        if let Ok(root) = self.roots.single() {
            return Ok(root.0.path());
        }
        if let Ok(failure) = self.failures.single() {
            return Err(ProjectsRootError::Unavailable(failure.0.clone()));
        }
        Err(ProjectsRootError::Uninitialized)
    }

    pub fn contains(&self, path: &Path) -> bool {
        self.path().is_ok_and(|root| path.starts_with(root))
    }
}
