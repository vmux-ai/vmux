use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::JobWake;

use crate::platform::{ExclusiveRename, StagingDir};

use super::repository::{CommandText, GitError};
use super::runtime::{GitTask, Runtime};

pub(super) struct RepositoryProvisionPlugin;

impl Plugin for RepositoryProvisionPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Runtime>()
            .add_message::<RepositoryProvisionRequest>()
            .add_message::<RepositoryProvisionCompleted>()
            .add_systems(Update, (finish, queue, start).chain());
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RepositoryProvisionOperation {
    Initialize {
        destination: PathBuf,
        initial_branch: String,
    },
    Clone {
        remote: String,
        destination: PathBuf,
    },
}

impl AsRef<Path> for RepositoryProvisionOperation {
    fn as_ref(&self) -> &Path {
        match self {
            Self::Initialize { destination, .. } | Self::Clone { destination, .. } => destination,
        }
    }
}

impl TryFrom<RepositoryProvisionOperation> for () {
    type Error = String;

    fn try_from(operation: RepositoryProvisionOperation) -> Result<Self, Self::Error> {
        let (staging, stdout, stderr, ok) = match operation {
            RepositoryProvisionOperation::Initialize {
                destination,
                initial_branch,
            } => {
                let staging = RepositoryStaging::try_from(destination.as_path())?;
                if initial_branch.is_empty()
                    || initial_branch.starts_with('-')
                    || initial_branch.contains("..")
                    || initial_branch
                        .chars()
                        .any(|ch| ch.is_whitespace() || ch.is_control())
                {
                    return Err("invalid initial branch name".to_string());
                }
                let branch_arg = format!("--initial-branch={initial_branch}");
                let (stdout, stderr, ok) = CommandText::try_from((
                    staging.directory.path(),
                    ["init", "--quiet", &branch_arg].as_slice(),
                    PROVISION_TIMEOUT,
                ))
                .map_err(|error| error.0)?
                .0;
                (staging, stdout, stderr, ok)
            }
            RepositoryProvisionOperation::Clone {
                remote,
                destination,
            } => {
                let staging = RepositoryStaging::try_from(destination.as_path())?;
                let (stdout, stderr, ok) = CommandText::try_from((
                    staging.directory.path(),
                    ["clone", "--", &remote, "."].as_slice(),
                    PROVISION_TIMEOUT,
                ))
                .map_err(|error| error.0)?
                .0;
                (staging, stdout, stderr, ok)
            }
        };
        if !ok {
            return Err(GitError::from((stdout.as_str(), stderr.as_str())).0);
        }
        ExclusiveRename::try_from((staging.directory.path(), staging.destination.as_path()))
            .map_err(|error| error.to_string())?;
        Ok(())
    }
}

#[derive(Message, Clone, Debug)]
pub struct RepositoryProvisionRequest {
    pub requester: Entity,
    pub operation: RepositoryProvisionOperation,
}

#[derive(Message, Clone, Debug)]
pub struct RepositoryProvisionCompleted {
    pub requester: Entity,
    pub result: Result<(), String>,
}

#[derive(Component)]
struct RepositoryProvisionTask {
    requesters: Vec<Entity>,
    destination: PathBuf,
    operation: RepositoryProvisionOperation,
    task: GitTask<Result<(), String>>,
}

#[derive(Component, Clone)]
struct PendingRepositoryProvision {
    requesters: Vec<Entity>,
    operation: RepositoryProvisionOperation,
}

impl PendingRepositoryProvision {
    const BACKLOG_LIMIT: usize = 8;
}

const PROVISION_TIMEOUT: Duration = Duration::from_secs(900);

struct RepositoryStaging {
    destination: PathBuf,
    directory: tempfile::TempDir,
}

impl TryFrom<&Path> for RepositoryStaging {
    type Error = String;

    fn try_from(destination: &Path) -> Result<Self, Self::Error> {
        if destination.exists() {
            return Err("repository destination already exists".to_string());
        }
        let parent = destination
            .parent()
            .ok_or_else(|| "repository destination has no parent".to_string())?;
        let directory = StagingDir::try_from(parent)?.0;
        Ok(Self {
            destination: destination.to_path_buf(),
            directory,
        })
    }
}

fn queue(
    mut requests: PopulatedMessageReader<RepositoryProvisionRequest>,
    mut pending: Query<&mut PendingRepositoryProvision>,
    mut running: Query<&mut RepositoryProvisionTask>,
    mut completed: MessageWriter<RepositoryProvisionCompleted>,
    mut commands: Commands,
) {
    let mut queued = HashMap::<PathBuf, (Entity, PendingRepositoryProvision)>::new();
    for request in requests.read() {
        let destination = PathBuf::from(vmux_path::PathIdentity::from(vmux_path::LexicalPath(
            request.operation.as_ref(),
        )));
        let mut accepted = false;
        for mut existing in &mut pending {
            if vmux_path::PathIdentity::from(vmux_path::LexicalPath(existing.operation.as_ref()))
                .as_path()
                != destination.as_path()
            {
                continue;
            }
            if existing.operation == request.operation {
                existing.requesters.push(request.requester);
            } else {
                completed.write(RepositoryProvisionCompleted {
                    requester: request.requester,
                    result: Err("repository destination is already being provisioned".into()),
                });
            }
            accepted = true;
            break;
        }
        if accepted {
            continue;
        }
        for mut existing in &mut running {
            if existing.destination != destination {
                continue;
            }
            if existing.operation == request.operation {
                existing.requesters.push(request.requester);
            } else {
                completed.write(RepositoryProvisionCompleted {
                    requester: request.requester,
                    result: Err("repository destination is already being provisioned".into()),
                });
            }
            accepted = true;
            break;
        }
        if accepted {
            continue;
        }
        if let Some((entity, existing)) = queued.get_mut(&destination) {
            if existing.operation == request.operation {
                existing.requesters.push(request.requester);
                commands.entity(*entity).insert(existing.clone());
            } else {
                completed.write(RepositoryProvisionCompleted {
                    requester: request.requester,
                    result: Err("repository destination is already being provisioned".into()),
                });
            }
            continue;
        }
        if pending.iter().count() + running.iter().count() + queued.len()
            >= PendingRepositoryProvision::BACKLOG_LIMIT
        {
            completed.write(RepositoryProvisionCompleted {
                requester: request.requester,
                result: Err("repository provision queue is full".into()),
            });
            continue;
        }
        let provision = PendingRepositoryProvision {
            requesters: vec![request.requester],
            operation: request.operation.clone(),
        };
        let entity = commands.spawn(provision.clone()).id();
        queued.insert(destination, (entity, provision));
    }
}

fn start(
    pending: Populated<(Entity, &PendingRepositoryProvision)>,
    runtime: Res<Runtime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let wake = wake.as_deref().map(|wake| wake.0.clone());
    for (entity, pending) in &pending {
        let operation = pending.operation.clone();
        let destination = PathBuf::from(vmux_path::PathIdentity::from(vmux_path::LexicalPath(
            operation.as_ref(),
        )));
        let queued_operation = operation.clone();
        let Some(task) = GitTask::try_from((&runtime.operations, wake.clone(), move || {
            <()>::try_from(operation)
        }))
        .ok() else {
            break;
        };
        commands
            .entity(entity)
            .remove::<PendingRepositoryProvision>()
            .insert(RepositoryProvisionTask {
                requesters: pending.requesters.clone(),
                destination,
                operation: queued_operation,
                task,
            });
    }
}

fn finish(
    mut tasks: Populated<(Entity, &mut RepositoryProvisionTask)>,
    pending: Query<(), With<PendingRepositoryProvision>>,
    wake: Option<Res<JobWake>>,
    mut completed: MessageWriter<RepositoryProvisionCompleted>,
    mut commands: Commands,
) {
    let mut finished_any = false;
    for (entity, mut task) in &mut tasks {
        let Some(result) = task.task.next() else {
            continue;
        };
        finished_any = true;
        let result = result.unwrap_or_else(|_| Err("repository provision worker panicked".into()));
        for requester in &task.requesters {
            completed.write(RepositoryProvisionCompleted {
                requester: *requester,
                result: result.clone(),
            });
        }
        commands.entity(entity).despawn();
    }
    if finished_any
        && !pending.is_empty()
        && let Some(wake) = wake.as_deref()
    {
        wake.0.wake_by_ref();
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn duplicate_requests_share_one_pending_operation() {
        let root = tempfile::tempdir().unwrap();
        let destination = root.path().join("repo");
        let operation = RepositoryProvisionOperation::Initialize {
            destination,
            initial_branch: "main".to_string(),
        };
        let first = Entity::from_bits(1);
        let second = Entity::from_bits(2);
        let mut app = App::new();
        app.add_message::<RepositoryProvisionRequest>()
            .add_message::<RepositoryProvisionCompleted>()
            .add_systems(Update, queue);
        app.world_mut().write_message(RepositoryProvisionRequest {
            requester: first,
            operation: operation.clone(),
        });
        app.world_mut().write_message(RepositoryProvisionRequest {
            requester: second,
            operation,
        });

        app.update();

        let mut pending = app.world_mut().query::<&PendingRepositoryProvision>();
        let pending = pending.iter(app.world()).collect::<Vec<_>>();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].requesters, vec![first, second]);
    }

    #[test]
    fn failed_clone_removes_staging_and_destination() {
        let root = tempfile::tempdir().unwrap();
        let destination = root.path().join("repo");
        let operation = RepositoryProvisionOperation::Clone {
            remote: root.path().join("missing").to_string_lossy().into_owned(),
            destination: destination.clone(),
        };

        assert!(<()>::try_from(operation).is_err());
        assert!(!destination.exists());
        assert!(fs::read_dir(root.path()).unwrap().next().is_none());
    }

    #[test]
    fn initialize_moves_a_complete_repository_into_place() {
        let root = tempfile::tempdir().unwrap();
        let destination = root.path().join("repo");
        let operation = RepositoryProvisionOperation::Initialize {
            destination: destination.clone(),
            initial_branch: "main".to_string(),
        };

        <()>::try_from(operation).unwrap();

        assert!(destination.join(".git").is_dir());
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 1);
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn destination_created_during_provision_is_not_replaced() {
        let root = tempfile::tempdir().unwrap();
        let destination = root.path().join("repo");
        let staging = RepositoryStaging::try_from(destination.as_path()).unwrap();
        fs::create_dir(&destination).unwrap();
        fs::write(destination.join("existing"), "keep").unwrap();

        assert!(
            ExclusiveRename::try_from((staging.directory.path(), staging.destination.as_path()))
                .is_err()
        );
        assert_eq!(
            fs::read_to_string(destination.join("existing")).unwrap(),
            "keep"
        );
    }
}
