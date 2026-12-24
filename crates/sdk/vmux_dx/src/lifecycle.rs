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
use crate::Retirement;
use crate::Running;
use crate::Settings;
use crate::Started;
use crate::Step;
use crate::cli_package;
use crate::execution::Failure;
use crate::package;
use crate::publication;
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
use bevy_ecs::system::SystemParam;
use vmux_ecs::CreatedAt;
use vmux_ecs::OperationState;
use vmux_ecs::cli::CliResult;

pub(crate) struct LifecyclePlugin;

impl bevy_app::Plugin for LifecyclePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (receive, cancel, (collect, apply).chain(), retire)
                .chain()
                .in_set(ExecuteStep::Lifecycle),
        )
        .add_systems(Update, finish.in_set(ExecutionSet::Finish));
    }
}

fn receive(mailbox: Res<Mailbox>, mut messages: MessageWriter<Completion>, mut commands: Commands) {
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

#[derive(SystemParam)]
struct Drains<'w, 's> {
    running: Query<'w, 's, (Entity, &'static Started), With<Running>>,
    packages: package::Drains<'w, 's>,
    standalone: Query<'w, 's, &'static cli_package::Witness>,
    publications: Query<'w, 's, &'static publication::Request>,
}

impl Drains<'_, '_> {
    fn pending(&self, context: Entity) -> bool {
        self.running
            .iter()
            .any(|(_, started)| started.context == context)
            || self.packages.pending(context)
            || self
                .standalone
                .iter()
                .any(|witness| witness.context == context)
            || self
                .publications
                .iter()
                .any(|request| request.context == context)
    }

    fn pending_other(&self, context: Entity, excluding: Entity) -> bool {
        self.running
            .iter()
            .any(|(entity, started)| entity != excluding && started.context == context)
            || self.packages.pending(context)
            || self
                .standalone
                .iter()
                .any(|witness| witness.context == context)
            || self
                .publications
                .iter()
                .any(|request| request.context == context)
    }
}

fn cancel(
    signals: Option<Res<signals::Signals>>,
    drains: Drains,
    mut operations: Query<(Entity, &mut OperationState), (With<Accepted>, Without<CliResult>)>,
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
        if !drains.pending(entity) {
            commands
                .entity(entity)
                .insert(CliResult(Ok((128 + signal) as u8)));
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
            root.insert(CliResult(Ok(self.code)));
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
                    commands.entity(completion.context).insert(CliResult(Ok((128
                        + crate::platform::SignalPending::from(()).0.unwrap_or(15))
                        as u8)));
                } else {
                    *state = OperationState::Failed;
                    commands
                        .entity(completion.context)
                        .insert(CliResult(Err("Development step ownership changed".into())));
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
            commands.entity(completion.context).insert(CliResult(Err(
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
struct Receipt(std::result::Result<(), Failure>);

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
    drains: Drains,
    mailbox: Res<Mailbox>,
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
                .insert(CliResult(Err("Development step ownership changed".into())));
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
                    if let Some(identity) = identity {
                        settings.0.set("APPLE_SIGNING_IDENTITY", &identity.0);
                    }
                    for path in artifacts.into_iter().flat_map(|items| &items.0) {
                        commands.spawn((
                            Name::new(path.display().to_string()),
                            Artifact(path.clone()),
                            CreatedAt::now(),
                            vmux_ecs::Ready,
                            Completed,
                            ChildOf(root),
                        ));
                    }
                    if let Some(tool_path) = tool_path {
                        settings.0.set(tool_path.key, &tool_path.path);
                        if tool_path.key == "TAILWINDCSS_BIN" {
                            settings.0.set("TAILWINDCSS", &tool_path.path);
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
                    code: error.code() as u8,
                    diagnostic: error.to_string(),
                    defer_exit: drains.pending_other(root, entity),
                });
            }
        }
        commands.entity(entity).remove::<Receipt>();
    }
}

fn retire(
    requests: Query<(Entity, &Retirement, &OperationState), Without<CliResult>>,
    failed: Query<(Entity, &FailedExit), Without<CliResult>>,
    drains: Drains,
    mut commands: Commands,
) {
    for (entity, failure, state) in &requests {
        if drains.pending(entity) {
            continue;
        };
        let result = if *state == OperationState::Canceled {
            CliResult(Ok(
                (128 + crate::platform::SignalPending::from(()).0.unwrap_or(15)) as u8,
            ))
        } else {
            CliResult(Err(failure.0.to_string()))
        };
        commands.entity(entity).insert(result);
    }
    for (entity, exit) in &failed {
        if drains.pending(entity) {
            continue;
        }
        commands.entity(entity).insert(CliResult(Ok(exit.0)));
    }
}

fn finish(
    operations: Query<
        (Entity, &Children, &OperationState),
        (With<Accepted>, Without<AutoBuild>, Without<CliResult>),
    >,
    drains: Drains,
    origins: Query<&Started>,
    completed: Query<Entity, With<Completed>>,
    mut commands: Commands,
) {
    for (entity, children, state) in &operations {
        if *state == OperationState::Canceled || drains.pending(entity) {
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
                .insert((OperationState::Succeeded, CliResult::default()));
        }
    }
}
