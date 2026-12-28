use std::path::{Path, PathBuf};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_contract::{PageOpenDeferred, PageOpenError};

use super::{
    CancelCheckout, CheckoutFailed, CheckoutPrepared, CheckoutTargetRevision, CommitCheckout,
    ManagedWorktreeRoot, PageOpenWaitForWorktree, PreparedCheckout, RestoreCheckout,
    TabWorktreePending, TabWorktreeReady,
};
use crate::host::page_context::PendingWorkspaceSelection;
use crate::tab::{Tab, TabWorkspace, TabWorktree, TabWorktreeUnavailable};

pub(super) struct ReconcilePlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct ReconcileFinishSet;

impl Plugin for ReconcilePlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(queue_added)
            .add_observer(commit)
            .configure_sets(Update, (Step::Prepare, Step::Finish, Step::Resume).chain())
            .add_systems(
                Update,
                (ensure_workspaces, retire, start)
                    .chain()
                    .in_set(Step::Prepare),
            )
            .add_systems(
                Update,
                finish.in_set(Step::Finish).in_set(ReconcileFinishSet),
            )
            .add_systems(Update, resume_page_open.in_set(Step::Resume));
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Step {
    Prepare,
    Finish,
    Resume,
}

#[derive(Component)]
pub(super) struct TabWorktreeTask {
    startup_dir: Option<String>,
    workspace: TabWorkspace,
    metadata: TabWorktree,
    pub(super) operation: Entity,
    pub(super) revision: u64,
}

#[derive(Component)]
struct ReconcileApplied;

fn ensure_workspaces(
    tabs: Populated<(Entity, &Tab, Option<&TabWorktree>), Without<TabWorkspace>>,
    mut commands: Commands,
) {
    for (entity, tab, worktree) in &tabs {
        let Some(project_dir) = worktree
            .map(|worktree| worktree.repo_root.as_str())
            .filter(|path| !path.is_empty())
            .or(tab.startup_dir.as_deref())
        else {
            continue;
        };
        let project_dir = Path::new(project_dir)
            .canonicalize()
            .unwrap_or_else(|_| PathBuf::from(project_dir));
        commands.entity(entity).insert(TabWorkspace {
            project_dir: project_dir.to_string_lossy().into_owned(),
        });
    }
}

fn queue_added(
    trigger: On<Add<TabWorktree>>,
    ready: Query<(), With<TabWorktreeReady>>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    if !ready.contains(entity) {
        commands.entity(entity).try_insert(TabWorktreePending);
    }
}

fn retire(
    pending: Populated<(
        Entity,
        &TabWorktreeTask,
        Option<&Tab>,
        Option<&TabWorkspace>,
        Option<&TabWorktree>,
        Option<&CheckoutTargetRevision>,
        Has<PendingWorkspaceSelection>,
        Has<TabWorktreeReady>,
    )>,
    mut cancels: MessageWriter<CancelCheckout>,
    mut commands: Commands,
) {
    for (tab, task, current, workspace, metadata, revision, selecting, ready) in &pending {
        if !selecting
            && current.is_some_and(|tab| tab.startup_dir == task.startup_dir)
            && workspace == Some(&task.workspace)
            && metadata == Some(&task.metadata)
            && revision.is_some_and(|revision| revision.0 == task.revision)
        {
            continue;
        }
        cancels.write(CancelCheckout {
            operation: task.operation,
        });
        commands
            .entity(tab)
            .remove::<(TabWorktreeTask, ReconcileApplied)>();
        if ready {
            commands.entity(tab).remove::<TabWorktreePending>();
        }
    }
}

fn start(
    pending: Populated<Entity, (With<TabWorktreePending>, Without<TabWorktreeTask>)>,
    tabs: Query<
        (
            &Tab,
            &TabWorkspace,
            &TabWorktree,
            Option<&CheckoutTargetRevision>,
        ),
        (
            Without<TabWorktreeReady>,
            Without<PendingWorkspaceSelection>,
        ),
    >,
    managed_root: Single<&ManagedWorktreeRoot>,
    mut requests: MessageWriter<RestoreCheckout>,
    mut commands: Commands,
) {
    for entity in &pending {
        let Ok((tab, workspace, metadata, current)) = tabs.get(entity) else {
            continue;
        };
        let checkout = if metadata.checkout_dir.is_empty() {
            match &tab.startup_dir {
                Some(directory) => PathBuf::from(directory),
                None => {
                    commands
                        .entity(entity)
                        .remove::<TabWorktreePending>()
                        .insert(TabWorktreeUnavailable {
                            message: "managed worktree checkout path is missing".into(),
                        });
                    continue;
                }
            }
        } else {
            PathBuf::from(&metadata.checkout_dir)
        };
        let revision = current.map_or(1, |current| current.0.wrapping_add(1).max(1));
        let operation = commands
            .spawn((
                Name::new("Restore saved tab checkout"),
                vmux_ecs::OperationBundle::named("tab.checkout.restore"),
                vmux_ecs::OperationTarget::new(entity),
                vmux_ecs::OperationTargetRevision(revision),
            ))
            .id();
        commands.entity(entity).insert((
            CheckoutTargetRevision(revision),
            TabWorktreeTask {
                startup_dir: tab.startup_dir.clone(),
                workspace: workspace.clone(),
                metadata: metadata.clone(),
                operation,
                revision,
            },
        ));
        requests.write(RestoreCheckout {
            operation,
            directory: workspace.project_dir.clone().into(),
            managed_root: managed_root.0.clone(),
            checkout,
            branch: metadata.branch.clone(),
            base_ref: metadata.base_ref.clone(),
        });
    }
}

fn finish(
    mut prepared: MessageReader<CheckoutPrepared>,
    mut failures: MessageReader<CheckoutFailed>,
    resolved: Query<&PreparedCheckout>,
    mut pending: Query<(Entity, &mut TabWorktreeTask)>,
    mut tabs: Query<&mut Tab>,
    states: Query<&vmux_ecs::OperationState>,
    ready: Query<(), With<TabWorktreeReady>>,
    mut commands: Commands,
) {
    for message in prepared.read() {
        let Ok(prepared) = resolved.get(message.operation) else {
            continue;
        };
        for (entity, mut task) in &mut pending {
            if task.operation != message.operation {
                continue;
            }
            let Ok(mut tab) = tabs.get_mut(entity) else {
                continue;
            };
            let activation = &prepared.activation;
            tab.startup_dir = Some(activation.execution_dir.to_string_lossy().into_owned());
            task.startup_dir = tab.startup_dir.clone();
            task.metadata = activation.metadata.clone();
            task.workspace.project_dir = activation.ready.project_dir.clone();
            commands
                .entity(entity)
                .insert((
                    task.workspace.clone(),
                    activation.metadata.clone(),
                    activation.ready.clone(),
                    ReconcileApplied,
                ))
                .remove::<TabWorktreeUnavailable>();
        }
    }
    for failure in failures.read() {
        for (entity, task) in &pending {
            if task.operation != failure.operation {
                continue;
            }
            commands
                .entity(entity)
                .remove::<(TabWorktreeTask, TabWorktreePending, ReconcileApplied)>()
                .insert(TabWorktreeUnavailable {
                    message: failure.error.clone(),
                });
        }
    }
    for (entity, task) in &pending {
        if states
            .get(task.operation)
            .is_ok_and(|state| *state == vmux_ecs::OperationState::Succeeded)
        {
            commands
                .entity(entity)
                .remove::<(TabWorktreeTask, TabWorktreePending, ReconcileApplied)>();
        } else if states
            .get(task.operation)
            .is_ok_and(|state| *state == vmux_ecs::OperationState::Canceled)
        {
            commands
                .entity(entity)
                .remove::<(TabWorktreeTask, ReconcileApplied)>();
            if ready.contains(entity) {
                commands.entity(entity).remove::<TabWorktreePending>();
            }
        }
    }
}

fn commit(
    trigger: On<Add<ReconcileApplied>>,
    tabs: Query<&TabWorktreeTask>,
    mut commits: MessageWriter<CommitCheckout>,
) {
    let tab = trigger.event_target();
    if let Ok(task) = tabs.get(tab) {
        commits.write(CommitCheckout {
            operation: task.operation,
            target: tab,
            revision: task.revision,
        });
    }
}

fn resume_page_open(
    waiting: Populated<(Entity, &PageOpenWaitForWorktree)>,
    tabs: Query<(
        Has<TabWorktreePending>,
        Has<TabWorktreeTask>,
        Option<&TabWorktreeReady>,
        Option<&TabWorktreeUnavailable>,
    )>,
    mut commands: Commands,
) {
    for (entity, waiting) in &waiting {
        let Ok((pending, running, ready, unavailable)) = tabs.get(waiting.tab) else {
            commands
                .entity(entity)
                .remove::<(PageOpenWaitForWorktree, PageOpenDeferred)>()
                .insert(PageOpenError {
                    message: "tab closed while preparing its worktree".to_string(),
                });
            continue;
        };
        if pending || running {
            continue;
        }
        if let Some(unavailable) = unavailable {
            commands
                .entity(entity)
                .remove::<(PageOpenWaitForWorktree, PageOpenDeferred)>()
                .insert(PageOpenError {
                    message: unavailable.message.clone(),
                });
            continue;
        }
        if ready.is_none() {
            continue;
        }
        commands
            .entity(entity)
            .remove::<(PageOpenWaitForWorktree, PageOpenDeferred)>();
    }
}
