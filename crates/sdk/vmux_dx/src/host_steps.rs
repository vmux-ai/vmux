use std::result;
use std::sync::mpsc;
use std::thread;

use bevy_app::App;
use bevy_ecs::prelude::*;
use bevy_ecs::query::{QueryData, QueryFilter};
use bevy_ecs::system::SystemParam;
use vmux_ecs::OperationState;
use vmux_ecs::cli::CliOutcome;

use crate::debug;
use crate::environment::Environment;
use crate::execution::Failure;
use crate::repository::Checkout;
use crate::steps::{ConfiguredToolPath, ProducedArtifacts};
use crate::{
    Assigned, Attempt, Completion, InputRow, Lease, Mailbox, NativeSubmitted, Result, Running,
    Settings,
};

mod commands;
mod setup;
mod simulator;

pub(crate) struct HostStepsPlugin;

impl bevy_app::Plugin for HostStepsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((setup::SetupPlugin, commands::CommandsPlugin));
    }
}

#[derive(QueryData)]
pub struct NativeStep {
    pub entity: Entity,
    pub parent: Option<&'static ChildOf>,
    pub attempt: &'static Attempt,
    pub captured: &'static debug::Captured,
    pub checkout: &'static Checkout,
    pub settings: &'static Settings,
}

#[derive(QueryFilter)]
pub struct ReadyNativeStep {
    _running: With<Running>,
    _unsubmitted: Without<NativeSubmitted>,
    _unassigned: Without<Assigned>,
}

#[derive(SystemParam)]
pub struct NativeRunner<'w, 's> {
    operations: Query<'w, 's, InputRow, Without<CliOutcome>>,
    mailbox: Single<'w, 's, &'static Mailbox>,
    commands: Commands<'w, 's>,
}

impl NativeRunner<'_, '_> {
    pub fn spawn<F>(
        &mut self,
        step: &NativeStepItem<'_, '_>,
        name: &'static str,
        execute: F,
    ) -> bool
    where
        F: FnOnce(
                &Checkout,
                Environment,
                &mpsc::SyncSender<(Entity, ConfiguredToolPath)>,
                &mpsc::SyncSender<(Entity, ProducedArtifacts)>,
                Entity,
            ) -> Result<()>
            + Send
            + 'static,
    {
        let entity = step.entity;
        let parent = step.parent;
        let attempt = step.attempt;
        let captured = step.captured;
        let checkout = step.checkout;
        let settings = step.settings;
        if parent.is_none_or(|parent| parent.parent() != captured.root)
            || attempt.0 != captured.attempt
        {
            self.commands.entity(entity).despawn();
            if self
                .operations
                .get(captured.root)
                .is_ok_and(|(_, _, _, _, _, state)| *state == OperationState::Running)
            {
                self.commands
                    .entity(captured.root)
                    .remove::<Lease>()
                    .insert((
                        OperationState::Failed,
                        CliOutcome(Err("Development step ownership changed".into())),
                    ));
            }
            return false;
        }
        let Ok((_, _, _storage, lease, executable, _)) = self.operations.get(captured.root) else {
            return false;
        };
        let checkout = checkout.clone();
        let mut environment = settings.0.clone();
        if let Some(executable) = executable {
            environment.set(
                "VMUX_DX_PROVIDER_EXECUTABLE",
                executable.path.as_path().as_os_str(),
            );
        }
        let lease = lease.map(|lease| lease.0.clone());
        let sender = self.mailbox.sender.clone();
        let tool_path_tx = self.mailbox.tool_path_tx.clone();
        let artifacts_tx = self.mailbox.artifacts_tx.clone();
        let wake = self.mailbox.wake.clone();
        let root = captured.root;
        let attempt = attempt.0;
        self.commands.entity(entity).insert(NativeSubmitted);
        thread::spawn(move || {
            let _lease = lease;
            let result = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                crate::platform::SignalChecked::try_from(()).map(|value| value.0)?;
                execute(&checkout, environment, &tool_path_tx, &artifacts_tx, entity)
            })) {
                Ok(Ok(())) => Ok(()),
                Ok(Err(error)) => Err(Failure::from_error(error).context(name)),
                Err(_) => Err(Failure::message("Development step panicked")),
            };
            let _ = sender.send(Completion {
                entity,
                context: root,
                attempt,
                result,
            });
            wake.unpark();
        });
        true
    }

    pub fn mark_submitted(&mut self, entity: Entity) {
        self.commands.entity(entity).insert(NativeSubmitted);
    }

    pub fn complete(
        &self,
        entity: Entity,
        context: Entity,
        attempt: u64,
        result: result::Result<(), String>,
    ) {
        let _ = self.mailbox.sender.send(Completion {
            entity,
            context,
            attempt,
            result: result.map_err(Failure::message),
        });
        self.mailbox.wake.unpark();
    }
}
