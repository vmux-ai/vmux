use std::sync::mpsc;
use std::thread;

use bevy_app::App;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::OperationState;
use vmux_ecs::cli::CliResult;

use crate::debug;
use crate::environment::Environment;
use crate::execution::Failure;
use crate::repository::Checkout;
use crate::signals;
use crate::steps::{ConfiguredToolPath, ProducedArtifacts};
use crate::{
    Assigned, Attempt, Completion, Inputs, Lease, Mailbox, NativeSubmitted, Result, Running,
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

pub(crate) type NativeReady<'w, 's, W> = Query<
    'w,
    's,
    (
        Entity,
        &'static W,
        Option<&'static ChildOf>,
        &'static Attempt,
        &'static debug::Captured,
        &'static Checkout,
        &'static Settings,
    ),
    (With<Running>, Without<NativeSubmitted>, Without<Assigned>),
>;

#[derive(SystemParam)]
pub(crate) struct NativeRunner<'w, 's> {
    operations: Inputs<'w, 's>,
    mailbox: Res<'w, Mailbox>,
    commands: Commands<'w, 's>,
}

impl NativeRunner<'_, '_> {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn spawn<F>(
        &mut self,
        entity: Entity,
        parent: Option<&ChildOf>,
        attempt: &Attempt,
        captured: &debug::Captured,
        checkout: &Checkout,
        settings: &Settings,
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
                        CliResult(Err("Development step ownership changed".into())),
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
                crate::driver::workspace::ExecutableOps(executable)
                    .path()
                    .as_os_str(),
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
                signals::SignalDriver::check()?;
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
}
