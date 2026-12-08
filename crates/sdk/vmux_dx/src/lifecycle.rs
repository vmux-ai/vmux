use crate::Accepted;
use crate::Artifact;
use crate::Attempt;
use crate::Cancellations;
use crate::Completed;
use crate::Completion;
use crate::Completions;
use crate::ExecuteStep;
use crate::ExecutionSet;
use crate::Finishing;
use crate::Lease;
use crate::Mailbox;
use crate::Retirement;
use crate::Running;
use crate::Settings;
use crate::Started;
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
use crate::steps::ResolvedExecutable;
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
    let tool_paths = mailbox.tool_path_rx.lock().unwrap();
    while let Ok((entity, tool_path)) = tool_paths.try_recv() {
        commands.entity(entity).try_insert(tool_path);
    }
    drop(tool_paths);
    let artifacts = mailbox.artifacts_rx.lock().unwrap();
    while let Ok((entity, produced)) = artifacts.try_recv() {
        commands.entity(entity).try_insert(produced);
    }
    drop(artifacts);
    let receiver = mailbox.receiver.lock().unwrap();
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
    standalone: cli_package::Drains<'w, 's>,
    publications: publication::Drains<'w, 's>,
}

impl Drains<'_, '_> {
    fn pending(&self, context: Entity) -> bool {
        self.running
            .iter()
            .any(|(_, started)| started.context == context)
            || self.packages.pending(context)
            || self.standalone.pending(context)
            || self.publications.pending(context)
    }

    fn pending_other(&self, context: Entity, excluding: Entity) -> bool {
        self.running
            .iter()
            .any(|(entity, started)| entity != excluding && started.context == context)
            || self.packages.pending(context)
            || self.standalone.pending(context)
            || self.publications.pending(context)
    }
}

fn cancel(
    signals: Option<Res<signals::Signals>>,
    drains: Drains,
    mut operations: Cancellations,
    mut commands: Commands,
) {
    if signals.is_none() {
        return;
    }
    let Some(signal) = signals::SignalDriver::pending() else {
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

#[derive(SystemParam)]
struct Replies<'w, 's> {
    commands: Commands<'w, 's>,
}

impl Replies<'_, '_> {
    fn send(&mut self, entity: Entity, result: CliResult) {
        self.commands.entity(entity).insert(result);
    }

    fn fail_step(&mut self, root: Entity, step: Entity, error: &Failure, defer_exit: bool) {
        self.commands
            .entity(root)
            .insert(tui::FailedDiagnostic(error.to_string()));
        self.commands
            .entity(step)
            .remove::<Running>()
            .insert((Completed, OperationState::Failed));
        if defer_exit {
            signals::SignalDriver::terminate_all_children();
            self.commands
                .entity(root)
                .insert(FailedExit(error.code() as u8));
        } else {
            self.send(root, CliResult(Ok(error.code() as u8)));
        }
    }

    fn request_auto_build(&mut self, root: Entity, step: Entity) {
        self.commands.write_message(tui::Notice {
            root: Some(root),
            tone: tui::NoticeTone::Info,
            text: "No up-to-date desktop build for this commit; building before launch".into(),
        });
        self.commands
            .entity(step)
            .insert(Name::new("Check existing artifact"));
        self.commands
            .entity(root)
            .insert(AutoBuild)
            .remove::<Planned>();
    }
}

fn collect(
    mut completions: MessageReader<Completion>,
    steps: Completions,
    mut operations: Query<(&mut Settings, &mut OperationState), With<Accepted>>,
    mut replies: Replies,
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
            replies.commands.entity(completion.entity).despawn();
            if let Ok((_, mut state)) = operations.get_mut(completion.context) {
                if *state == OperationState::Canceled {
                    replies.send(
                        completion.context,
                        CliResult(Ok(
                            (128 + signals::SignalDriver::pending().unwrap_or(15)) as u8
                        )),
                    );
                } else {
                    *state = OperationState::Failed;
                    replies.send(
                        completion.context,
                        CliResult(Err("Development step ownership changed".into())),
                    );
                }
            }
            continue;
        }
        let Ok((_, state)) = operations.get_mut(completion.context) else {
            continue;
        };
        if *state == OperationState::Canceled {
            replies
                .commands
                .entity(completion.entity)
                .remove::<(Running, Lease)>()
                .insert((Completed, OperationState::Canceled));
            continue;
        }
        if *state != OperationState::Running {
            replies
                .commands
                .entity(completion.entity)
                .remove::<(Running, Lease)>()
                .insert((Completed, OperationState::Failed));
            replies.send(
                completion.context,
                CliResult(Err("Development operation is no longer running".into())),
            );
            continue;
        }
        replies
            .commands
            .entity(completion.entity)
            .insert(Receipt(completion.result.clone()));
    }
}

#[derive(Component)]
#[component(immutable)]
struct Receipt(std::result::Result<(), Failure>);

type Applying<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Started,
        Option<&'static ChildOf>,
        Option<&'static Attempt>,
        &'static Receipt,
    ),
>;

type StepOutputs<'w, 's> = Query<
    'w,
    's,
    (
        Option<&'static ResolvedExecutable>,
        Option<&'static ResolvedIdentity>,
        Option<&'static ProducedArtifacts>,
        Option<&'static ConfiguredToolPath>,
        Has<MissingArtifact>,
    ),
>;

fn apply(
    receipts: Applying,
    outputs: StepOutputs,
    mut operations: Query<(&mut Settings, &mut OperationState), With<Accepted>>,
    leases: Query<&Lease>,
    drains: Drains,
    mailbox: Res<Mailbox>,
    mut replies: Replies,
) {
    for (entity, started, parent, attempt, receipt) in &receipts {
        let Ok((mut settings, mut state)) = operations.get_mut(started.context) else {
            continue;
        };
        if parent.is_none_or(|parent| parent.parent() != started.context)
            || attempt.is_none_or(|attempt| attempt.0 != started.attempt)
        {
            replies.commands.entity(entity).despawn();
            *state = OperationState::Failed;
            replies.send(
                started.context,
                CliResult(Err("Development step ownership changed".into())),
            );
            continue;
        }
        if *state != OperationState::Running {
            replies
                .commands
                .entity(entity)
                .remove::<(Running, Lease, Receipt)>()
                .insert((Completed, state.clone()));
            continue;
        }
        let parent = parent.unwrap();
        match &receipt.0 {
            Ok(()) => {
                if let Ok(lease) = leases.get(entity) {
                    replies
                        .commands
                        .entity(started.context)
                        .insert(Lease(lease.0.clone()));
                    replies.commands.entity(entity).remove::<Lease>();
                }
                if let Ok((executable, identity, artifacts, tool_path, missing)) =
                    outputs.get(entity)
                {
                    if let Some(executable) = executable {
                        replies
                            .commands
                            .entity(parent.parent())
                            .insert(executable.0.clone())
                            .remove::<Lease>();
                    }
                    if let Some(identity) = identity {
                        settings.0.set("APPLE_SIGNING_IDENTITY", &identity.0);
                    }
                    if let Some(artifacts) = artifacts {
                        for path in &artifacts.0 {
                            replies.commands.spawn((
                                Name::new(path.display().to_string()),
                                Artifact(path.clone()),
                                CreatedAt::now(),
                                vmux_ecs::Ready,
                                Completed,
                                ChildOf(parent.parent()),
                            ));
                        }
                    }
                    if let Some(tool_path) = tool_path {
                        settings.0.set(tool_path.key, &tool_path.path);
                        if tool_path.key == "TAILWINDCSS_BIN" {
                            settings.0.set("TAILWINDCSS", &tool_path.path);
                        }
                    }
                    if missing {
                        replies.request_auto_build(parent.parent(), entity);
                        mailbox.wake.unpark();
                    }
                }
                replies
                    .commands
                    .entity(entity)
                    .remove::<Running>()
                    .insert((Completed, OperationState::Succeeded));
            }
            Err(error) => {
                *state = if signals::SignalDriver::pending().is_some() {
                    OperationState::Canceled
                } else {
                    OperationState::Failed
                };
                let defer_exit = drains.pending_other(parent.parent(), entity);
                replies.fail_step(parent.parent(), entity, error, defer_exit);
            }
        }
        replies.commands.entity(entity).remove::<Receipt>();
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
                (128 + signals::SignalDriver::pending().unwrap_or(15)) as u8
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
    operations: Finishing,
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
