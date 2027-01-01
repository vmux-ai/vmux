use crate::Accepted;
use crate::Admission;
use crate::Artifact;
use crate::Attempt;
use crate::Completed;
use crate::Completion;
use crate::ExecuteStep;
use crate::ExecutionSet;
use crate::Lease;
use crate::Mailbox;
use crate::PendingDrain;
use crate::Retirement;
use crate::Running;
use crate::Settings;
use crate::Started;
use crate::Step;
use crate::execution::Failure;
use crate::routing::AutoBuild;
use crate::routing::Planned;
use crate::signals;
use crate::steps::ConfiguredToolPath;
use crate::steps::MissingArtifact;
use crate::steps::ProducedArtifacts;
use crate::steps::ResolvedIdentity;
use crate::tui;
use bevy_app::App;
use bevy_app::Update;
use bevy_ecs::prelude::*;
use vmux_ecs::CreatedAt;
use vmux_ecs::OperationState;
use vmux_ecs::cli::CliOutcome;

pub(crate) struct LifecyclePlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Phase {
    Ingest,
    Settle,
}

impl bevy_app::Plugin for LifecyclePlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (Phase::Ingest, Phase::Settle)
                .chain()
                .in_set(ExecuteStep::Lifecycle),
        )
        .add_systems(Update, (receive, cancel).chain().in_set(Phase::Ingest))
        .add_systems(
            Update,
            (collect, apply, retire).chain().in_set(Phase::Settle),
        )
        .add_systems(Update, finish.in_set(ExecutionSet::Finish));
    }
}

fn receive(
    mailbox: Single<&Mailbox>,
    mut messages: MessageWriter<Completion>,
    mut commands: Commands,
) {
    let tool_paths = mailbox
        .tool_path_rx
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    while let Ok((entity, tool_path)) = tool_paths.try_recv() {
        commands.entity(entity).try_insert(tool_path);
    }
    drop(tool_paths);
    let artifacts = mailbox
        .artifacts_rx
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    while let Ok((entity, produced)) = artifacts.try_recv() {
        commands.entity(entity).try_insert(produced);
    }
    drop(artifacts);
    let receiver = mailbox
        .receiver
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    while let Ok(completion) = receiver.try_recv() {
        messages.write(completion);
    }
}

#[derive(Component)]
struct FailedExit(u8);

fn cancel(
    signals: Option<Res<signals::Signals>>,
    running: Query<&Started, With<Running>>,
    pending_drains: Query<&PendingDrain>,
    mut operations: Query<(Entity, &mut OperationState), (With<Accepted>, Without<CliOutcome>)>,
    mut commands: Commands,
) {
    if signals.is_none() {
        return;
    }
    let Some(signal) = crate::platform::SignalPending::from(()).0 else {
        return;
    };
    for (entity, mut state) in &mut operations {
        *state = OperationState::Canceled;
        let pending = running.iter().any(|started| started.context == entity)
            || pending_drains.iter().any(|drain| drain.context == entity);
        if !pending {
            commands
                .entity(entity)
                .insert(CliOutcome(Ok((128 + signal) as u8)));
        }
    }
}

struct FailStep {
    root: Entity,
    step: Entity,
    code: u8,
    diagnostic: String,
    defer_exit: bool,
}

impl Command for FailStep {
    type Out = ();

    fn apply(self, world: &mut World) {
        if let Ok(mut root) = world.get_entity_mut(self.root) {
            root.insert(tui::FailedDiagnostic(self.diagnostic));
        }
        if let Ok(mut step) = world.get_entity_mut(self.step) {
            step.remove::<Running>()
                .insert((Completed, OperationState::Failed));
        }
        if self.defer_exit {
            let _ = crate::platform::ChildrenTerminated::from(());
            if let Ok(mut root) = world.get_entity_mut(self.root) {
                root.insert(FailedExit(self.code));
            }
        } else if let Ok(mut root) = world.get_entity_mut(self.root) {
            root.insert(CliOutcome(Ok(self.code)));
        }
    }
}

fn collect(
    mut completions: MessageReader<Completion>,
    steps: Query<
        (Option<&ChildOf>, Option<&Attempt>, &Started),
        (With<Running>, With<Step>, Without<Admission>),
    >,
    mut operations: Query<(&mut Settings, &mut OperationState), With<Accepted>>,
    mut commands: Commands,
) {
    for completion in completions.read() {
        let Ok((parent, attempt, started)) = steps.get(completion.entity) else {
            continue;
        };
        if started.context != completion.context || started.attempt != completion.attempt {
            continue;
        };
        if attempt.is_none_or(|attempt| attempt.0 != completion.attempt)
            || parent.is_none_or(|parent| parent.parent() != completion.context)
        {
            commands.entity(completion.entity).despawn();
            if let Ok((_, mut state)) = operations.get_mut(completion.context) {
                if *state == OperationState::Canceled {
                    commands
                        .entity(completion.context)
                        .insert(CliOutcome(Ok((128
                            + crate::platform::SignalPending::from(()).0.unwrap_or(15))
                            as u8)));
                } else {
                    *state = OperationState::Failed;
                    commands
                        .entity(completion.context)
                        .insert(CliOutcome(Err("Development step ownership changed".into())));
                }
            }
            continue;
        }
        let Ok((_, state)) = operations.get_mut(completion.context) else {
            continue;
        };
        if *state == OperationState::Canceled {
            commands
                .entity(completion.entity)
                .remove::<(Running, Lease)>()
                .insert((Completed, OperationState::Canceled));
            continue;
        }
        if *state != OperationState::Running {
            commands
                .entity(completion.entity)
                .remove::<(Running, Lease)>()
                .insert((Completed, OperationState::Failed));
            commands.entity(completion.context).insert(CliOutcome(Err(
                "Development operation is no longer running".into(),
            )));
            continue;
        }
        commands
            .entity(completion.entity)
            .insert(Receipt(completion.result.clone()));
    }
}

#[derive(Component)]
#[component(immutable)]
struct Receipt(Result<(), Failure>);

fn apply(
    receipts: Query<(
        Entity,
        &Started,
        Option<&ChildOf>,
        Option<&Attempt>,
        &Receipt,
    )>,
    outputs: Query<(
        Option<&crate::workspace::Executable>,
        Option<&ResolvedIdentity>,
        Option<&ProducedArtifacts>,
        Option<&ConfiguredToolPath>,
        Has<MissingArtifact>,
    )>,
    mut operations: Query<(&mut Settings, &mut OperationState), With<Accepted>>,
    leases: Query<&Lease>,
    running: Query<(Entity, &Started), With<Running>>,
    pending_drains: Query<&PendingDrain>,
    mailbox: Single<&Mailbox>,
    mut commands: Commands,
) {
    for (entity, started, parent, attempt, receipt) in &receipts {
        let Ok((mut settings, mut state)) = operations.get_mut(started.context) else {
            continue;
        };
        let root = started.context;
        if parent.is_none_or(|parent| parent.parent() != root)
            || attempt.is_none_or(|attempt| attempt.0 != started.attempt)
        {
            commands.entity(entity).despawn();
            *state = OperationState::Failed;
            commands
                .entity(root)
                .insert(CliOutcome(Err("Development step ownership changed".into())));
            continue;
        }
        if *state != OperationState::Running {
            commands
                .entity(entity)
                .remove::<(Running, Lease, Receipt)>()
                .insert((Completed, state.clone()));
            continue;
        }
        match &receipt.0 {
            Ok(()) => {
                if let Ok(lease) = leases.get(entity) {
                    commands.entity(root).insert(Lease(lease.0.clone()));
                    commands.entity(entity).remove::<Lease>();
                }
                if let Ok((executable, identity, artifacts, tool_path, missing)) =
                    outputs.get(entity)
                {
                    if let Some(executable) = executable {
                        commands
                            .entity(root)
                            .insert(executable.clone())
                            .remove::<Lease>();
                    }
                    let vals = &mut settings.0.values;
                    if let Some(identity) = identity {
                        vals.insert("APPLE_SIGNING_IDENTITY".into(), (&identity.0).into());
                    }
                    for path in artifacts.into_iter().flat_map(|items| &items.0) {
                        commands.spawn((
                            Name::new(path.display().to_string()),
                            Artifact(path.clone()),
                            CreatedAt(vmux_ecs::UnixMillis::now().0),
                            vmux_ecs::Ready,
                            Completed,
                            ChildOf(root),
                        ));
                    }
                    if let Some(tool_path) = tool_path {
                        vals.insert(tool_path.key.into(), (&tool_path.path).into());
                        if tool_path.key == "TAILWINDCSS_BIN" {
                            vals.insert("TAILWINDCSS".into(), (&tool_path.path).into());
                        }
                    }
                    if missing {
                        let text =
                            "No up-to-date desktop build for this commit; building before launch"
                                .into();
                        commands.write_message(tui::Notice {
                            root: Some(root),
                            tone: tui::NoticeTone::Info,
                            text,
                        });
                        commands
                            .entity(entity)
                            .insert(Name::new("Check existing artifact"));
                        commands.entity(root).insert(AutoBuild).remove::<Planned>();
                        mailbox.wake.unpark();
                    }
                }
                commands
                    .entity(entity)
                    .remove::<Running>()
                    .insert((Completed, OperationState::Succeeded));
            }
            Err(error) => {
                *state = if crate::platform::SignalPending::from(()).0.is_some() {
                    OperationState::Canceled
                } else {
                    OperationState::Failed
                };
                commands.queue(FailStep {
                    root,
                    step: entity,
                    code: error.code as u8,
                    diagnostic: error.to_string(),
                    defer_exit: running
                        .iter()
                        .any(|(other, started)| other != entity && started.context == root)
                        || pending_drains.iter().any(|drain| drain.context == root),
                });
            }
        }
        commands.entity(entity).remove::<Receipt>();
    }
}

fn retire(
    requests: Query<(Entity, &Retirement, &OperationState), Without<CliOutcome>>,
    failed: Query<(Entity, &FailedExit), Without<CliOutcome>>,
    running: Query<&Started, With<Running>>,
    pending_drains: Query<&PendingDrain>,
    mut commands: Commands,
) {
    for (entity, failure, state) in &requests {
        if running.iter().any(|started| started.context == entity)
            || pending_drains.iter().any(|drain| drain.context == entity)
        {
            continue;
        };
        let result = if *state == OperationState::Canceled {
            CliOutcome(Ok(
                (128 + crate::platform::SignalPending::from(()).0.unwrap_or(15)) as u8,
            ))
        } else {
            CliOutcome(Err(failure.0.to_string()))
        };
        commands.entity(entity).insert(result);
    }
    for (entity, exit) in &failed {
        if running.iter().any(|started| started.context == entity)
            || pending_drains.iter().any(|drain| drain.context == entity)
        {
            continue;
        }
        commands.entity(entity).insert(CliOutcome(Ok(exit.0)));
    }
}

fn finish(
    operations: Query<
        (Entity, &Children, &OperationState),
        (With<Accepted>, Without<AutoBuild>, Without<CliOutcome>),
    >,
    running: Query<&Started, With<Running>>,
    pending_drains: Query<&PendingDrain>,
    origins: Query<&Started>,
    completed: Query<Entity, With<Completed>>,
    mut commands: Commands,
) {
    for (entity, children, state) in &operations {
        if *state == OperationState::Canceled
            || running.iter().any(|started| started.context == entity)
            || pending_drains.iter().any(|drain| drain.context == entity)
        {
            continue;
        }
        let mut ready = true;
        for child in children.iter() {
            if !completed.contains(child)
                || origins
                    .get(child)
                    .is_ok_and(|started| started.context != entity)
            {
                ready = false;
                break;
            }
        }
        if ready {
            commands
                .entity(entity)
                .insert((OperationState::Succeeded, CliOutcome::default()));
        }
    }
}
