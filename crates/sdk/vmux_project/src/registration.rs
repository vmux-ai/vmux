use std::path::{Path, PathBuf};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::entity_disabling::Disabled;
use bevy_ecs::prelude::*;
use bevy_ecs::system::{Commands as WorldCommands, SystemParam};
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

#[derive(SystemParam)]
pub struct Registrations<'w, 's> {
    roots: Query<
        'w,
        's,
        (
            Entity,
            &'static Root,
            Has<Ready>,
            Option<&'static LoadError>,
        ),
    >,
    records: Query<
        'w,
        's,
        (
            Entity,
            &'static ChildOf,
            &'static ProjectId,
            &'static Name,
            &'static Cwd,
            &'static Repository,
            &'static Revision,
        ),
        (With<Registered>, Allow<Disabled>),
    >,
    projects: Query<
        'w,
        's,
        (Entity, &'static ChildOf, &'static ProjectId),
        (With<Project>, Allow<Disabled>),
    >,
    hidden: Query<'w, 's, (&'static ChildOf, &'static ProjectId), (With<Hidden>, Allow<Disabled>)>,
    archived:
        Query<'w, 's, (&'static ChildOf, &'static ProjectId), (With<Archived>, Allow<Disabled>)>,
    unused: Query<'w, 's, Entity, UnusedProjects>,
}

type UnusedProjects = (With<Project>, Without<Registered>);

impl Registrations<'_, '_> {
    pub fn ready(&self, root: &Path) -> Result<bool, Error> {
        let mut found = None;
        for (_, directory, loaded, error) in &self.roots {
            if directory.0 != root {
                continue;
            }
            if found.is_some() {
                return Err(Error::Duplicate);
            }
            if let Some(error) = error {
                return Err(error.0.clone());
            }
            found = Some(loaded);
        }
        Ok(found.unwrap_or(false))
    }

    pub fn snapshot(&self, root: &Path) -> Snapshot {
        let mut snapshot = Snapshot::default();
        for (_, parent, id, name, directory, repository, revision) in &self.records {
            if !self.owns(parent.parent(), root) {
                continue;
            }
            snapshot.projects.insert(
                id.0.clone(),
                Record::capture(name, directory, repository, revision),
            );
        }
        for (parent, id) in &self.hidden {
            if self.owns(parent.parent(), root) {
                snapshot.hidden.insert(id.0.clone());
            }
        }
        for (parent, id) in &self.archived {
            if self.owns(parent.parent(), root) {
                snapshot.archived.insert(id.0.clone());
            }
        }
        snapshot
    }

    pub fn get(&self, root: &Path, url: &str) -> Option<(&Name, &Cwd, &Repository, &Revision)> {
        for (_, parent, id, name, directory, repository, revision) in &self.records {
            if id.0 == url && self.owns(parent.parent(), root) {
                return Some((name, directory, repository, revision));
            }
        }
        None
    }

    pub fn directory(&self, root: &Path, url: &str) -> Result<Option<PathBuf>, Error> {
        self.ready(root)?;
        for (parent, id) in &self.hidden {
            if id.0 == url && self.owns(parent.parent(), root) {
                return Err(Error::NotFound);
            }
        }
        Ok(self
            .get(root, url)
            .map(|(_, directory, _, _)| directory.0.clone()))
    }

    pub fn url_for_directory(&self, root: &Path, directory: &Path) -> Option<String> {
        let mut selected = None;
        for (_, parent, id, _, cwd, _, _) in &self.records {
            if !self.owns(parent.parent(), root) || !directory.starts_with(&cwd.0) {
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
        selected.map(|(url, _)| url)
    }

    fn entity(&self, owner: Entity, url: &str) -> Result<Option<Entity>, Error> {
        let mut selected = None;
        for (entity, parent, id) in &self.projects {
            if parent.parent() != owner || id.0 != url {
                continue;
            }
            if selected.is_some() {
                return Err(Error::Duplicate);
            }
            selected = Some(entity);
        }
        Ok(selected)
    }

    fn save_target(
        &self,
        owner: Entity,
        project: &ProjectSaved,
        expected: u64,
    ) -> Result<(Option<Entity>, Revision), Error> {
        let target = self.entity(owner, &project.id.0)?;
        let (_, root, _, _) = self.roots.get(owner).map_err(|_| Error::NotFound)?;
        let name = project.name.trim();
        if name.is_empty() || name.len() > 256 || name.contains(['\0', '\n', '\r']) {
            return Err(Error::InvalidName);
        }
        let current = self
            .get(&root.0, &project.id.0)
            .map_or(Revision(0), |(_, _, _, revision)| *revision);
        let Some(next) = current.next() else {
            return Err(Error::Conflict);
        };
        if project.root != root.0 || current.0 != expected {
            return Err(Error::Conflict);
        }
        if self.duplicate_directory(owner, &project.id.0, &project.directory) {
            return Err(Error::Duplicate);
        }
        Ok((target, next))
    }

    fn duplicate_directory(&self, owner: Entity, url: &str, directory: &Path) -> bool {
        self.records
            .iter()
            .any(|(_, p, id, _, dir, ..)| p.parent() == owner && id.0 != url && dir.0 == directory)
    }

    fn validate_save(
        &self,
        owner: Entity,
        root: &Path,
        request: &PendingProjectSave,
    ) -> Result<(Option<Entity>, Revision), Error> {
        self.ready(root)?;
        self.save_target(owner, &request.project, request.expected)
    }

    fn validate_entity(
        &self,
        owner: Entity,
        root: &Path,
        url: &str,
    ) -> Result<Option<Entity>, Error> {
        self.ready(root)?;
        self.entity(owner, url)
    }

    fn spawn_proposal_base(
        &self,
        owner: Entity,
        requester: Entity,
        operation: Entity,
        ticket: Ticket,
        target: Option<Entity>,
        id: ProjectId,
        commands: &mut WorldCommands,
    ) -> Entity {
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
        proposal.id()
    }

    fn spawn_save_proposal(
        &self,
        (owner, requester, operation, ticket, target): (
            Entity,
            Entity,
            Entity,
            Ticket,
            Option<Entity>,
        ),
        request: &PendingProjectSave,
        revision: Revision,
        commands: &mut WorldCommands,
    ) -> Entity {
        let lease = self.spawn_proposal_base(
            owner,
            requester,
            operation,
            ticket,
            target,
            request.project.id.clone(),
            commands,
        );
        commands.entity(lease).insert((
            SaveIntent,
            Name::new(request.project.name.trim().to_string()),
            Cwd(request.project.directory.clone()),
            Repository(request.project.repository.clone()),
            revision,
        ));
        lease
    }

    fn spawn_remove_proposal(
        &self,
        (owner, requester, operation, ticket, target): (
            Entity,
            Entity,
            Entity,
            Ticket,
            Option<Entity>,
        ),
        root: &Path,
        url: &str,
        commands: &mut WorldCommands,
    ) -> Entity {
        let lease = self.spawn_proposal_base(
            owner,
            requester,
            operation,
            ticket,
            target,
            ProjectId(url.to_string()),
            commands,
        );
        commands.entity(lease).insert(RemoveIntent);
        if let Some((_, directory, _, _)) = self.get(root, url) {
            commands.entity(lease).insert(directory.clone());
        }
        lease
    }

    fn spawn_archive_proposal(
        &self,
        (owner, requester, operation, ticket, target): (
            Entity,
            Entity,
            Entity,
            Ticket,
            Option<Entity>,
        ),
        request: &PendingProjectArchive,
        commands: &mut WorldCommands,
    ) -> Entity {
        let lease = self.spawn_proposal_base(
            owner,
            requester,
            operation,
            ticket,
            target,
            ProjectId(request.url.clone()),
            commands,
        );
        commands.entity(lease).insert(Archive(request.archived));
        lease
    }

    fn spawn_write_proposal(
        &self,
        context: (Entity, Entity, Entity, Ticket, Option<Entity>),
        root: &Path,
        intents: (
            Option<(&PendingProjectSave, Revision)>,
            Option<&PendingProjectRemoval>,
            Option<&PendingProjectArchive>,
        ),
        commands: &mut WorldCommands,
    ) -> Option<Entity> {
        let (save, remove, archive) = intents;
        if let Some((save, revision)) = save {
            Some(self.spawn_save_proposal(context, save, revision, commands))
        } else if let Some(remove) = remove {
            Some(self.spawn_remove_proposal(context, root, &remove.url, commands))
        } else {
            archive.map(|archive| self.spawn_archive_proposal(context, archive, commands))
        }
    }

    fn owns(&self, entity: Entity, root: &Path) -> bool {
        self.roots
            .get(entity)
            .is_ok_and(|(_, dir, ..)| dir.0 == root)
    }
}
