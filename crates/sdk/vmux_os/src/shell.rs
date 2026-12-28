use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_job::{BlockingTaskPlugin, JobSet};

pub use model::{
    AllowedUrlSchemes, DeepLinkError, DeepLinkIngress, DeepLinkReceived, DeepLinkRejected,
    DeepLinkSchemes, OpenExternalUrlRequest, RevealPathRequest, ShellBackend, ShellDryRunEntry,
    ShellDryRunLog, ShellError, ShellOperationCompleted, ShellOperationId, ShellOperationKind,
    ShellOutcome, TrashPathRequest,
};
pub(crate) use model::{
    PendingOpenExternal, PendingRevealPath, PendingTrashPath, ShellTaskOutcome,
};

use crate::platform::shell::ShellPlatformPlugin;
use dispatch::ShellDispatchPlugin;

mod dispatch;
mod model;

pub struct ShellPlugin;

impl Plugin for ShellPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            BlockingTaskPlugin::<ShellTaskOutcome>::default(),
            ShellPlatformPlugin,
            ShellDispatchPlugin,
        ))
        .init_resource::<ShellBackend>()
        .add_message::<OpenExternalUrlRequest>()
        .add_message::<RevealPathRequest>()
        .add_message::<TrashPathRequest>()
        .add_message::<ShellOperationCompleted>()
        .add_message::<DeepLinkIngress>()
        .add_message::<DeepLinkReceived>()
        .add_message::<DeepLinkRejected>()
        .configure_sets(
            Update,
            (
                ShellSet::Dispatch.before(JobSet::Submit),
                ShellSet::Complete.in_set(JobSet::Apply),
            ),
        );
        if app
            .world_mut()
            .query::<&AllowedUrlSchemes>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut().spawn((
                Name::new("Allowed URL schemes"),
                AllowedUrlSchemes::default(),
            ));
        }
        if app
            .world_mut()
            .query::<&DeepLinkSchemes>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut()
                .spawn((Name::new("Deep link schemes"), DeepLinkSchemes::default()));
        }
        if app
            .world_mut()
            .query_filtered::<Entity, With<ShellDryRunLog>>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut()
                .spawn((Name::new("Shell dry-run log"), ShellDryRunLog::default()));
        }
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ShellSet {
    Dispatch,
    Complete,
}
