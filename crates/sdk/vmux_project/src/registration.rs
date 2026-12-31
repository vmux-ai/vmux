use std::path::{Path, PathBuf};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::entity_disabling::Disabled;
use bevy_ecs::prelude::*;
use bevy_ecs::query::{QueryData, QueryFilter};
use bevy_ecs::system::Commands as WorldCommands;
use vmux_ecs::{Cwd, EntityTarget, IdentityIndexPlugin, Ready, Revision, StatusPlugin};

#[cfg(feature = "contracts")]
use crate::contract::{
    ProjectActionMenuRequest, ProjectArchiveRequest, ProjectCloneRequest,
    ProjectCollectionViewRequest, ProjectCreateRequest, ProjectDeleteConfirmRequest,
    ProjectDeleteRequest, ProjectFolderPickRequest, ProjectFormCloseRequest,
    ProjectFormNameRequest, ProjectFormOpenRequest, ProjectFormRepositoryRequest,
    ProjectFormSourceRequest, ProjectImportRequest, ProjectSaveRequest, ProjectSessionsViewRequest,
};
use crate::{ProjectId, Record, Snapshot};
use commit::RegistrationCommitPlugin;
use lifecycle::RegistrationLoadPlugin;
use model::{Archive, Clock, Prepared, Proposal, RemoveIntent, RequestedProject, SaveIntent};
use write::RegistrationWritePlugin;

#[cfg(feature = "filesystem")]
pub(super) use model::Writing;
pub use model::{
    AliasCompleted, AliasRequest, Archived, Error, Hidden, LoadCompleted, LoadError, LoadRequest,
    PendingProjectArchive, PendingProjectRemoval, PendingProjectSave, Project, ProjectChanged,
    ProjectSaved, Registered, Repository, Root, StoreSet, Ticket, WriteCompleted, WriteResult,
    WriteTaskRequest,
};

mod commit;
mod lifecycle;
mod model;
mod write;

pub struct ProjectPlugin;

#[vmux_ecs::system_set]
enum WritePhase {
    Aliases,
    Finish,
    Prepare,
    Dispatch,
    Prune,
}

impl Plugin for ProjectPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            StatusPlugin,
            IdentityIndexPlugin::<ProjectId>::default(),
            RegistrationLoadPlugin,
            RegistrationWritePlugin,
            RegistrationCommitPlugin,
        ))
        .init_resource::<Clock>()
        .add_message::<LoadRequest>()
        .add_message::<LoadCompleted>()
        .add_message::<WriteTaskRequest>()
        .add_message::<WriteResult>()
        .add_message::<AliasRequest>()
        .add_message::<AliasCompleted>()
        .add_message::<WriteCompleted>()
        .add_message::<ProjectSaved>()
        .add_message::<ProjectChanged>()
        .configure_sets(Update, (StoreSet::Load, StoreSet::Write).chain())
        .configure_sets(
            Update,
            (
                WritePhase::Aliases,
                WritePhase::Finish,
                WritePhase::Prepare,
                WritePhase::Dispatch,
                WritePhase::Prune,
            )
                .chain()
                .in_set(StoreSet::Write),
        );
        #[cfg(feature = "contracts")]
        app.add_message::<ProjectCreateRequest>()
            .add_message::<ProjectImportRequest>()
            .add_message::<ProjectCloneRequest>()
            .add_message::<ProjectArchiveRequest>()
            .add_message::<ProjectDeleteRequest>()
            .add_message::<ProjectCollectionViewRequest>()
            .add_message::<ProjectFormOpenRequest>()
            .add_message::<ProjectFormCloseRequest>()
            .add_message::<ProjectFormNameRequest>()
            .add_message::<ProjectFormSourceRequest>()
            .add_message::<ProjectFormRepositoryRequest>()
            .add_message::<ProjectActionMenuRequest>()
            .add_message::<ProjectDeleteConfirmRequest>()
            .add_message::<ProjectSessionsViewRequest>()
            .add_message::<ProjectSaveRequest>()
            .add_message::<ProjectFolderPickRequest>();
    }
}

#[derive(QueryData)]
pub struct RegistrationData {
    pub entity: Entity,
    pub root: Option<&'static Root>,
    pub ready: Has<Ready>,
    pub load_error: Option<&'static LoadError>,
    pub parent: Option<&'static ChildOf>,
    pub id: Option<&'static ProjectId>,
    pub name: Option<&'static Name>,
    pub cwd: Option<&'static Cwd>,
    pub repository: Option<&'static Repository>,
    pub revision: Option<&'static Revision>,
    pub project: Has<Project>,
    pub registered: Has<Registered>,
    pub hidden: Has<Hidden>,
    pub archived: Has<Archived>,
}

#[derive(QueryFilter)]
pub struct RegistrationFilter {
    _entity: Or<(With<Root>, With<Project>)>,
    _disabled: Allow<Disabled>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RootReady(pub bool);

impl TryFrom<(&Query<'_, '_, RegistrationData, RegistrationFilter>, &Path)> for RootReady {
    type Error = Error;

    fn try_from(
        (registrations, root): (&Query<'_, '_, RegistrationData, RegistrationFilter>, &Path),
    ) -> Result<Self, Self::Error> {
        let mut found = None;
        for item in registrations {
            let Some(directory) = item.root else {
                continue;
            };
            if directory.0 != root {
                continue;
            }
            if found.is_some() {
                return Err(Error::Duplicate);
            }
            if let Some(error) = item.load_error {
                return Err(error.0.clone());
            }
            found = Some(item.ready);
        }
        Ok(Self(found.unwrap_or(false)))
    }
}

impl From<(&Query<'_, '_, RegistrationData, RegistrationFilter>, &Path)> for Snapshot {
    fn from(
        (registrations, root): (&Query<'_, '_, RegistrationData, RegistrationFilter>, &Path),
    ) -> Self {
        let mut snapshot = Self::default();
        for item in registrations {
            let (Some(parent), Some(id)) = (item.parent, item.id) else {
                continue;
            };
            let owns = registrations
                .get(parent.parent())
                .ok()
                .and_then(|owner| owner.root)
                .is_some_and(|dir| dir.0 == root);
            if !owns {
                continue;
            }
            if item.registered
                && let (Some(name), Some(directory), Some(repository), Some(revision)) =
                    (item.name, item.cwd, item.repository, item.revision)
            {
                snapshot.projects.insert(
                    id.0.clone(),
                    Record::from((name, directory, repository, revision)),
                );
            }
            if item.hidden {
                snapshot.hidden.insert(id.0.clone());
            }
            if item.archived {
                snapshot.archived.insert(id.0.clone());
            }
        }
        snapshot
    }
}

#[derive(Clone)]
pub struct RecordLookup(pub Option<Record>);

impl
    From<(
        &Query<'_, '_, RegistrationData, RegistrationFilter>,
        &Path,
        &str,
    )> for RecordLookup
{
    fn from(
        (registrations, root, url): (
            &Query<'_, '_, RegistrationData, RegistrationFilter>,
            &Path,
            &str,
        ),
    ) -> Self {
        for item in registrations {
            if !item.registered {
                continue;
            }
            let (
                Some(parent),
                Some(id),
                Some(name),
                Some(directory),
                Some(repository),
                Some(revision),
            ) = (
                item.parent,
                item.id,
                item.name,
                item.cwd,
                item.repository,
                item.revision,
            )
            else {
                continue;
            };
            let owns = registrations
                .get(parent.parent())
                .ok()
                .and_then(|owner| owner.root)
                .is_some_and(|dir| dir.0 == root);
            if id.0 == url && owns {
                return Self(Some(Record::from((name, directory, repository, revision))));
            }
        }
        Self(None)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirectoryLookup(pub Option<PathBuf>);

impl
    TryFrom<(
        &Query<'_, '_, RegistrationData, RegistrationFilter>,
        &Path,
        &str,
    )> for DirectoryLookup
{
    type Error = Error;

    fn try_from(
        (registrations, root, url): (
            &Query<'_, '_, RegistrationData, RegistrationFilter>,
            &Path,
            &str,
        ),
    ) -> Result<Self, Self::Error> {
        RootReady::try_from((registrations, root))?;
        for item in registrations {
            if !item.hidden {
                continue;
            }
            let (Some(parent), Some(id)) = (item.parent, item.id) else {
                continue;
            };
            let owns = registrations
                .get(parent.parent())
                .ok()
                .and_then(|owner| owner.root)
                .is_some_and(|dir| dir.0 == root);
            if id.0 == url && owns {
                return Err(Error::NotFound);
            }
        }
        Ok(Self(
            RecordLookup::from((registrations, root, url))
                .0
                .map(|record| record.directory),
        ))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UrlLookup(pub Option<String>);

impl
    From<(
        &Query<'_, '_, RegistrationData, RegistrationFilter>,
        &Path,
        &Path,
    )> for UrlLookup
{
    fn from(
        (registrations, root, directory): (
            &Query<'_, '_, RegistrationData, RegistrationFilter>,
            &Path,
            &Path,
        ),
    ) -> Self {
        let mut selected: Option<(String, usize)> = None;
        for item in registrations {
            if !item.registered {
                continue;
            }
            let (Some(parent), Some(id), Some(cwd)) = (item.parent, item.id, item.cwd) else {
                continue;
            };
            let owns = registrations
                .get(parent.parent())
                .ok()
                .and_then(|owner| owner.root)
                .is_some_and(|dir| dir.0 == root);
            if !owns || !directory.starts_with(&cwd.0) {
                continue;
            }
            let depth = cwd.0.components().count();
            if selected
                .as_ref()
                .is_none_or(|(_, previous)| depth > *previous)
            {
                selected = Some((id.0.clone(), depth));
            }
        }
        Self(selected.map(|(url, _)| url))
    }
}

#[derive(Clone, Copy)]
pub(super) struct ValidatedEntity(pub(super) Option<Entity>);

impl
    TryFrom<(
        &Query<'_, '_, RegistrationData, RegistrationFilter>,
        Entity,
        &Path,
        &str,
    )> for ValidatedEntity
{
    type Error = Error;

    fn try_from(
        (registrations, owner, root, url): (
            &Query<'_, '_, RegistrationData, RegistrationFilter>,
            Entity,
            &Path,
            &str,
        ),
    ) -> Result<Self, Self::Error> {
        RootReady::try_from((registrations, root))?;
        let mut selected = None;
        for item in registrations {
            if !item.project {
                continue;
            }
            let (Some(parent), Some(id)) = (item.parent, item.id) else {
                continue;
            };
            if parent.parent() != owner || id.0 != url {
                continue;
            }
            if selected.is_some() {
                return Err(Error::Duplicate);
            }
            selected = Some(item.entity);
        }
        Ok(Self(selected))
    }
}

#[derive(Clone, Copy)]
pub(super) struct ValidatedSave {
    pub(super) target: Option<Entity>,
    pub(super) revision: Revision,
}

impl
    TryFrom<(
        &Query<'_, '_, RegistrationData, RegistrationFilter>,
        Entity,
        &Path,
        &PendingProjectSave,
    )> for ValidatedSave
{
    type Error = Error;

    fn try_from(
        (registrations, owner, root_path, request): (
            &Query<'_, '_, RegistrationData, RegistrationFilter>,
            Entity,
            &Path,
            &PendingProjectSave,
        ),
    ) -> Result<Self, Self::Error> {
        let project = &request.project;
        let target =
            ValidatedEntity::try_from((registrations, owner, root_path, project.id.0.as_str()))?.0;
        let owner_root = registrations
            .get(owner)
            .ok()
            .and_then(|item| item.root)
            .ok_or(Error::NotFound)?;
        let name = project.name.trim();
        if name.is_empty() || name.len() > 256 || name.contains(['\0', '\n', '\r']) {
            return Err(Error::InvalidName);
        }
        let current =
            RecordLookup::from((registrations, owner_root.0.as_path(), project.id.0.as_str()))
                .0
                .map_or(Revision(0), |record| Revision(record.revision));
        let Some(next) = current.0.checked_add(1).map(Revision) else {
            return Err(Error::Conflict);
        };
        if project.root != owner_root.0 || current.0 != request.expected {
            return Err(Error::Conflict);
        }
        let duplicate_dir = registrations.iter().any(|item| {
            item.registered
                && item.parent.is_some_and(|p| p.parent() == owner)
                && item.id.is_some_and(|id| id.0 != project.id.0)
                && item.cwd.is_some_and(|dir| dir.0 == project.directory)
        });
        if duplicate_dir {
            return Err(Error::Duplicate);
        }
        Ok(Self {
            target,
            revision: next,
        })
    }
}

#[derive(Clone, Copy)]
pub(super) struct SpawnedProposal(pub(super) Option<Entity>);

impl
    From<(
        &Query<'_, '_, RegistrationData, RegistrationFilter>,
        (Entity, Entity, Entity, Ticket, Option<Entity>),
        &Path,
        (
            Option<(&PendingProjectSave, Revision)>,
            Option<&PendingProjectRemoval>,
            Option<&PendingProjectArchive>,
        ),
        &mut WorldCommands<'_, '_>,
    )> for SpawnedProposal
{
    fn from(
        (registrations, (owner, requester, operation, ticket, target), root, intents, commands): (
            &Query<'_, '_, RegistrationData, RegistrationFilter>,
            (Entity, Entity, Entity, Ticket, Option<Entity>),
            &Path,
            (
                Option<(&PendingProjectSave, Revision)>,
                Option<&PendingProjectRemoval>,
                Option<&PendingProjectArchive>,
            ),
            &mut WorldCommands<'_, '_>,
        ),
    ) -> Self {
        let (save, remove, archive) = intents;
        let id = if let Some((save, _)) = save {
            save.project.id.clone()
        } else if let Some(remove) = remove {
            ProjectId(remove.url.clone())
        } else if let Some(archive) = archive {
            ProjectId(archive.url.clone())
        } else {
            return Self(None);
        };
        let mut proposal = commands.spawn((
            Prepared {
                ticket,
                operation,
                requester,
            },
            Proposal,
            RequestedProject(id),
            ChildOf(owner),
        ));
        if let Some(target) = target {
            proposal.insert(EntityTarget::<Project>::new(target));
        }
        let lease = proposal.id();
        if let Some((save, revision)) = save {
            commands.entity(lease).insert((
                SaveIntent,
                Name::new(save.project.name.trim().to_string()),
                Cwd(save.project.directory.clone()),
                Repository(save.project.repository.clone()),
                revision,
            ));
        } else if let Some(remove) = remove {
            commands.entity(lease).insert(RemoveIntent);
            if let Some(record) = RecordLookup::from((registrations, root, remove.url.as_str())).0 {
                commands.entity(lease).insert(Cwd(record.directory));
            }
        } else if let Some(archive) = archive {
            commands.entity(lease).insert(Archive(archive.archived));
        }
        Self(Some(lease))
    }
}
