use std::path::{Path, PathBuf};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::{Commands as WorldCommands, SystemParam};
use vmux_ecs::{
    Cwd, EntityTarget, IdentityIndexPlugin, OperationPlugin, Ready, Revision, StatusPlugin,
};

use crate::{ProjectId, Record, Snapshot};
use commit::RegistrationCommitPlugin;
use lifecycle::RegistrationLoadPlugin;
use model::{
    Archive, Clock, Prepared, Proposal, Records, RemoveIntent, RequestedProject, SaveIntent,
};
use write::RegistrationWritePlugin;

#[cfg(feature = "filesystem")]
pub(super) use model::Writing;
pub use model::{
    AliasCompleted, AliasRequest, ArchiveProjectRequest, Archived, Error, Hidden, LoadCompleted,
    LoadError, LoadRequest, Project, ProjectChanged, ProjectSaved, Registered,
    RemoveProjectRequest, Repository, Root, SaveProjectRequest, StoreSet, Ticket, WriteCompleted,
    WriteResult, WriteTaskRequest,
};

mod commit;
mod lifecycle;
mod model;
mod write;

pub struct ProjectPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum WritePhase {
    Aliases,
    Finish,
    Prepare,
    Dispatch,
    Prune,
}

impl Plugin for ProjectPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<OperationPlugin>() {
            app.add_plugins(OperationPlugin);
        }
        if !app.is_plugin_added::<StatusPlugin>() {
            app.add_plugins(StatusPlugin);
        }
        app.add_plugins((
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
    }
}

#[derive(SystemParam)]
pub struct Registrations<'w, 's> {
    roots: RootStatus<'w, 's>,
    records: Records<'w, 's>,
    projects: Query<'w, 's, (Entity, &'static ChildOf, &'static ProjectId), With<Project>>,
    hidden: Query<'w, 's, (&'static ChildOf, &'static ProjectId), With<Hidden>>,
    archived: Query<'w, 's, (&'static ChildOf, &'static ProjectId), With<Archived>>,
    unused: Query<'w, 's, Entity, UnusedProjects>,
}

type RootStatus<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Root,
        Has<Ready>,
        Option<&'static LoadError>,
    ),
>;
type UnusedProjects = (
    With<Project>,
    Without<Registered>,
    Without<Hidden>,
    Without<Archived>,
);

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
    ) -> Result<Option<Entity>, Error> {
        let target = self.entity(owner, &project.id.0)?;
        let (_, root, _, _) = self.roots.get(owner).map_err(|_| Error::NotFound)?;
        let name = project.name.trim();
        if name.is_empty() || name.len() > 256 || name.contains(['\0', '\n', '\r']) {
            return Err(Error::InvalidName);
        }
        let current = self
            .get(&root.0, &project.id.0)
            .map_or(Revision(0), |(_, _, _, revision)| *revision);
        if project.root != root.0 || current.0 != expected || current.next().is_none() {
            return Err(Error::Conflict);
        }
        if self.duplicate_directory(owner, &project.id.0, &project.directory) {
            return Err(Error::Duplicate);
        }
        Ok(target)
    }

    fn duplicate_directory(&self, owner: Entity, url: &str, directory: &Path) -> bool {
        for (_, parent, id, _, current, _, _) in &self.records {
            if parent.parent() == owner && id.0 != url && current.0 == directory {
                return true;
            }
        }
        false
    }

    fn validate_save(
        &self,
        owner: Entity,
        root: &Path,
        request: &SaveProjectRequest,
    ) -> Result<Option<Entity>, Error> {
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

    #[allow(clippy::too_many_arguments)]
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

    #[allow(clippy::too_many_arguments)]
    fn spawn_save_proposal(
        &self,
        owner: Entity,
        root: &Path,
        requester: Entity,
        operation: Entity,
        ticket: Ticket,
        target: Option<Entity>,
        request: &SaveProjectRequest,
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
        let revision = self
            .get(root, &request.project.id.0)
            .map_or(Revision(0), |(_, _, _, revision)| *revision)
            .next()
            .unwrap();
        commands.entity(lease).insert((
            SaveIntent,
            Name::new(request.project.name.trim().to_string()),
            Cwd(request.project.directory.clone()),
            Repository(request.project.repository.clone()),
            revision,
        ));
        lease
    }

    #[allow(clippy::too_many_arguments)]
    fn spawn_remove_proposal(
        &self,
        owner: Entity,
        root: &Path,
        requester: Entity,
        operation: Entity,
        ticket: Ticket,
        target: Option<Entity>,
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

    #[allow(clippy::too_many_arguments)]
    fn spawn_archive_proposal(
        &self,
        owner: Entity,
        requester: Entity,
        operation: Entity,
        ticket: Ticket,
        target: Option<Entity>,
        request: &ArchiveProjectRequest,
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

    #[allow(clippy::too_many_arguments)]
    fn spawn_write_proposal(
        &self,
        owner: Entity,
        root: &Path,
        requester: Entity,
        operation: Entity,
        ticket: Ticket,
        target: Option<Entity>,
        save: Option<&SaveProjectRequest>,
        remove: Option<&RemoveProjectRequest>,
        archive: Option<&ArchiveProjectRequest>,
        commands: &mut WorldCommands,
    ) -> Entity {
        if let Some(save) = save {
            self.spawn_save_proposal(
                owner, root, requester, operation, ticket, target, save, commands,
            )
        } else if let Some(remove) = remove {
            self.spawn_remove_proposal(
                owner,
                root,
                requester,
                operation,
                ticket,
                target,
                &remove.url,
                commands,
            )
        } else {
            self.spawn_archive_proposal(
                owner,
                requester,
                operation,
                ticket,
                target,
                archive.unwrap(),
                commands,
            )
        }
    }

    fn owns(&self, entity: Entity, root: &Path) -> bool {
        self.roots
            .get(entity)
            .is_ok_and(|(_, directory, _, _)| directory.0 == root)
    }
}
