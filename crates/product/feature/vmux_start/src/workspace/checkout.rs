use std::collections::HashSet;
use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::command_bar::StartGoToBranch;
use vmux_contract::launcher::{HostsLauncher, WorkspaceSelectionError, WorkspaceSelectionState};
use vmux_ecs::{
    OperationBundle, OperationRetained, OperationState, OperationTarget, OperationTargetRevision,
    PageMetadata, UiEvent,
};
use vmux_feature::command::CommandBarWorkDirectory;
use vmux_git::worktree::{
    CancelCheckout, CheckoutFailed, CheckoutPrepared, CheckoutTargetRevision,
    CheckoutWorkDirectory, CommitCheckout, ManagedWorktreeRoot, PreparedCheckout,
    SelectBranchCheckout,
};
use vmux_i18n::translate;

use super::WorkspacePhase;
use super::{Applied, Chosen, LauncherCheckout, PickerRevision, Pinned, Selection};

pub(super) struct WorkspaceCheckoutPlugin;

impl Plugin for WorkspaceCheckoutPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(pick)
            .add_observer(apply)
            .add_observer(commit)
            .add_systems(
                Update,
                (retire, finish, failed)
                    .chain()
                    .in_set(WorkspacePhase::Checkout),
            );
    }
}

fn pick(
    trigger: On<UiEvent<StartGoToBranch>>,
    pages: Query<
        (
            &PageMetadata,
            Option<&CheckoutTargetRevision>,
            Option<&PickerRevision>,
        ),
        With<HostsLauncher>,
    >,
    selections: Query<&Selection>,
    root: Single<&ManagedWorktreeRoot>,
    mut requests: MessageWriter<SelectBranchCheckout>,
    mut cancels: MessageWriter<CancelCheckout>,
    mut commands: Commands,
) {
    let webview = trigger.event_target();
    let Ok((page, checkout_revision, picker_revision)) = pages.get(webview) else {
        return;
    };
    if !page.url.starts_with(crate::StartPlugin::url()) {
        return;
    }
    let request = &trigger.event().payload;
    if request.checkout.trim().is_empty() && !request.branch.trim().is_empty() {
        if let Ok(selection) = selections.get(webview) {
            commands
                .entity(selection.operation)
                .try_remove::<OperationRetained>();
            cancels.write(CancelCheckout {
                operation: selection.operation,
            });
        }
        let revision = checkout_revision.map_or(1, |revision| revision.0.wrapping_add(1).max(1));
        let next_picker = picker_revision.map_or(1, |revision| revision.0.wrapping_add(1).max(1));
        let operation = commands
            .spawn((
                Name::new("Launcher branch selection"),
                vmux_ecs::Active,
                LauncherCheckout,
                OperationBundle::try_new("launcher.checkout")
                    .expect("fixed launcher checkout kind"),
                OperationRetained,
                OperationTarget::new(webview),
                OperationTargetRevision(revision),
            ))
            .id();
        commands
            .entity(webview)
            .insert((
                Selection { operation },
                CheckoutTargetRevision(revision),
                PickerRevision(next_picker),
                WorkspaceSelectionState::Pending,
            ))
            .remove::<(Applied, WorkspaceSelectionError)>();
        requests.write(SelectBranchCheckout {
            operation,
            directory: PathBuf::from(request.project.trim()),
            managed_root: root.0.clone(),
            branch: request.branch.trim().to_string(),
        });
        return;
    }
    let path = if request.checkout.trim().is_empty() {
        &request.project
    } else {
        &request.checkout
    };
    commands.trigger(Chosen {
        webview,
        path: PathBuf::from(path),
    });
}

fn apply(
    trigger: On<Chosen>,
    pages: Query<(&PageMetadata, Option<&PickerRevision>), With<HostsLauncher>>,
    selections: Query<&Selection>,
    mut cancels: MessageWriter<CancelCheckout>,
    mut commands: Commands,
) {
    let request = trigger.event();
    let Ok((page, picker_revision)) = pages.get(request.webview) else {
        return;
    };
    if !page.url.starts_with(crate::StartPlugin::url()) {
        return;
    }
    if let Ok(selection) = selections.get(request.webview) {
        commands
            .entity(selection.operation)
            .try_remove::<OperationRetained>();
        commands
            .entity(selection.operation)
            .try_remove::<OperationRetained>();
        cancels.write(CancelCheckout {
            operation: selection.operation,
        });
    }
    let next_picker = picker_revision.map_or(1, |revision| revision.0.wrapping_add(1).max(1));
    commands
        .entity(request.webview)
        .insert(PickerRevision(next_picker))
        .remove::<Applied>();
    match request.path.canonicalize() {
        Ok(path) if path.is_dir() => {
            let directory = path.to_string_lossy().into_owned();
            commands
                .entity(request.webview)
                .insert((
                    Pinned,
                    CommandBarWorkDirectory(directory.clone()),
                    CheckoutWorkDirectory(directory),
                ))
                .remove::<(Selection, WorkspaceSelectionError)>()
                .insert(WorkspaceSelectionState::Ready);
        }
        _ => {
            commands
                .entity(request.webview)
                .remove::<Selection>()
                .insert((
                    WorkspaceSelectionError(translate("project-directory-unavailable")),
                    WorkspaceSelectionState::Failed,
                ));
        }
    }
}

fn retire(
    selections: Query<(Entity, &Selection, Option<&PageMetadata>)>,
    mut removed: RemovedComponents<Selection>,
    operations: Query<(Entity, Option<&OperationTarget>, &OperationState), With<LauncherCheckout>>,
    mut cancels: MessageWriter<CancelCheckout>,
    mut commands: Commands,
) {
    for (page, selection, metadata) in &selections {
        if metadata.is_some_and(|page| page.url.starts_with(crate::StartPlugin::url())) {
            continue;
        }
        commands
            .entity(selection.operation)
            .try_remove::<OperationRetained>();
        cancels.write(CancelCheckout {
            operation: selection.operation,
        });
        commands.entity(page).remove::<(
            Selection,
            Applied,
            WorkspaceSelectionState,
            WorkspaceSelectionError,
        )>();
    }
    for page in removed.read() {
        for (operation, target, state) in &operations {
            if target.is_some_and(|target| target.entity() == page)
                && !selections
                    .get(page)
                    .is_ok_and(|(_, selection, _)| selection.operation == operation)
                && matches!(state, OperationState::Pending | OperationState::Running)
            {
                cancels.write(CancelCheckout { operation });
            }
        }
    }
}

fn finish(
    mut prepared: PopulatedMessageReader<CheckoutPrepared>,
    operations: Query<(
        &OperationTarget,
        &OperationTargetRevision,
        &PreparedCheckout,
    )>,
    selections: Query<&Selection>,
    pages: Query<(&PageMetadata, &CheckoutTargetRevision), With<HostsLauncher>>,
    mut commands: Commands,
) {
    for prepared in prepared.read() {
        let Ok((target, revision, checkout)) = operations.get(prepared.operation) else {
            continue;
        };
        let page = target.entity();
        if !selections
            .get(page)
            .is_ok_and(|selection| selection.operation == prepared.operation)
        {
            continue;
        }
        if !pages.get(page).is_ok_and(|(metadata, current)| {
            metadata.url.starts_with(crate::StartPlugin::url()) && current.0 == revision.0
        }) {
            continue;
        }
        let directory = checkout
            .activation
            .execution_dir
            .to_string_lossy()
            .into_owned();
        commands.entity(page).insert((
            Pinned,
            Applied,
            CommandBarWorkDirectory(directory.clone()),
            CheckoutWorkDirectory(directory),
        ));
    }
}

fn commit(
    trigger: On<Add<Applied>>,
    selections: Query<(&Selection, &CheckoutTargetRevision)>,
    mut commits: MessageWriter<CommitCheckout>,
) {
    let page = trigger.event_target();
    if let Ok((selection, revision)) = selections.get(page) {
        commits.write(CommitCheckout {
            operation: selection.operation,
            target: page,
            revision: revision.0,
        });
    }
}

fn failed(
    mut failures: MessageReader<CheckoutFailed>,
    states: Query<&OperationState>,
    selections: Query<(Entity, &Selection)>,
    mut commands: Commands,
) {
    let mut handled = HashSet::new();
    for failure in failures.read() {
        for (page, selection) in &selections {
            if selection.operation != failure.operation {
                continue;
            }
            handled.insert(page);
            commands
                .entity(selection.operation)
                .try_remove::<OperationRetained>();
            commands
                .entity(page)
                .remove::<(Selection, Applied)>()
                .insert((
                    WorkspaceSelectionError(failure.error.clone()),
                    WorkspaceSelectionState::Failed,
                ));
        }
    }
    for (page, selection) in &selections {
        if handled.contains(&page) {
            continue;
        }
        match states.get(selection.operation).ok() {
            Some(OperationState::Succeeded) => {
                commands
                    .entity(selection.operation)
                    .try_remove::<OperationRetained>();
                commands
                    .entity(page)
                    .remove::<(Selection, Applied, WorkspaceSelectionError)>()
                    .insert(WorkspaceSelectionState::Ready);
            }
            Some(OperationState::Canceled) => {
                commands
                    .entity(selection.operation)
                    .try_remove::<OperationRetained>();
                commands.entity(page).remove::<(
                    Selection,
                    Applied,
                    WorkspaceSelectionState,
                    WorkspaceSelectionError,
                )>();
            }
            Some(OperationState::Failed) | None => {
                commands
                    .entity(selection.operation)
                    .try_remove::<OperationRetained>();
                commands
                    .entity(page)
                    .remove::<(Selection, Applied)>()
                    .insert((
                        WorkspaceSelectionError(translate("project-directory-unavailable")),
                        WorkspaceSelectionState::Failed,
                    ));
            }
            Some(OperationState::Pending | OperationState::Running) => {}
        }
    }
}
