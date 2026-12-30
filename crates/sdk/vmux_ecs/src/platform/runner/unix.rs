use crate::ShutdownComplete;
use crate::runner::{SignalListener, SignalShutdownTarget};
use crate::task::AsyncTaskHandle;
use bevy_app::{App, Plugin, PreStartup};
use bevy_ecs::prelude::*;
use tokio::signal;
use tokio::signal::unix::{self, SignalKind};

pub(crate) struct UnixRunnerPlatformPlugin;

impl Plugin for UnixRunnerPlatformPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(PreStartup, install_signals)
            .add_systems(ShutdownComplete, stop_signals);
    }
}

fn install_signals(
    mut commands: Commands,
    target: Option<Res<SignalShutdownTarget>>,
    existing: Query<(), With<SignalListener>>,
) {
    if !existing.is_empty() {
        return;
    }
    let Some(target) = target else {
        return;
    };
    let shutdown_tx = target.shutdown_tx.clone();
    let task = AsyncTaskHandle::from(target.runtime.spawn(async move {
        match unix::signal(SignalKind::terminate()) {
            Ok(mut sigterm) => {
                tokio::select! {
                    _ = signal::ctrl_c() => {}
                    _ = sigterm.recv() => {}
                }
            }
            Err(error) => {
                tracing::warn!(%error, "failed to install SIGTERM handler, waiting for Ctrl-C");
                let _ = signal::ctrl_c().await;
            }
        }
        let _ = shutdown_tx.send(()).await;
    }));
    commands.spawn((SignalListener, task));
}

fn stop_signals(mut commands: Commands, listeners: Query<Entity, With<SignalListener>>) {
    for entity in &listeners {
        commands.entity(entity).despawn();
    }
}
