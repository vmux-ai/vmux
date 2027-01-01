use std::error::Error;
use std::fmt;
use std::path::Path;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use bevy_ecs::query::{QueryData, QueryFilter, QuerySingleError};

use crate::mcp_credentials::{McpCredentialAccess, McpCredentialStorage};
use crate::{Paths, Profile, ProjectsDirectory};

pub use self::Directories as ProfileDirectories;
pub use self::SwitchRequested as ProfileSwitchRequested;
pub use bootstrap::{BootstrapSpec, BootstrapSpec as ProfileBootstrapSpec};
pub use migration::{
    MigrationComplete, MigrationComplete as ProfileMigrationComplete, MigrationRefusal,
    MigrationSpec, MigrationSpec as ProfileMigrationSpec,
};

mod bootstrap;
mod migration;

pub struct ProfilePlugin;

impl Plugin for ProfilePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<SwitchRequested>()
            .add_plugins((migration::MigrationPlugin, bootstrap::BootstrapPlugin));
    }
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct SwitchRequested {
    pub profile_id: String,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct ActiveProfile(pub Profile);

#[derive(Component, Clone, Debug)]
pub struct Directories(pub Paths);

#[derive(Component, Clone, Debug)]
pub struct McpCredentials {
    pub access: McpCredentialAccess,
    pub storage: McpCredentialStorage,
}

#[derive(QueryData)]
pub struct ActiveProfileQuery {
    pub entity: Entity,
    pub profile: &'static ActiveProfile,
    pub name: &'static Name,
    pub directories: &'static Directories,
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

impl Error for ProjectsRootError {}

impl From<QuerySingleError> for ProjectsRootError {
    fn from(_: QuerySingleError) -> Self {
        Self::Uninitialized
    }
}

#[derive(Component, Clone, Debug)]
pub struct ProjectsRoot(pub ProjectsDirectory);

#[derive(Component, Clone, Debug)]
pub struct ProjectsRootFailure(pub String);

#[derive(QueryData)]
pub struct ProjectsRootQuery {
    pub root: Option<&'static ProjectsRoot>,
    pub failure: Option<&'static ProjectsRootFailure>,
}

#[derive(QueryFilter)]
pub struct ProjectsRootFilter {
    _present: Or<(With<ProjectsRoot>, With<ProjectsRootFailure>)>,
}

impl<'w> TryFrom<&ProjectsRootQueryItem<'w, '_>> for &'w Path {
    type Error = ProjectsRootError;

    fn try_from(item: &ProjectsRootQueryItem<'w, '_>) -> Result<Self, Self::Error> {
        if let Some(root) = item.root {
            return Ok(root.0.as_ref());
        }
        if let Some(failure) = item.failure {
            return Err(ProjectsRootError::Unavailable(failure.0.clone()));
        }
        Err(ProjectsRootError::Uninitialized)
    }
}

impl<'w> TryFrom<ProjectsRootQueryItem<'w, '_>> for &'w Path {
    type Error = ProjectsRootError;

    fn try_from(item: ProjectsRootQueryItem<'w, '_>) -> Result<Self, Self::Error> {
        Self::try_from(&item)
    }
}
