use bevy_app::{App, AppExit, Plugin, Startup, Update};
use bevy_ecs::prelude::{Commands, Message, MessageReader, MessageWriter, Res, Resource};
use vmux_ecs::channel::{AsyncChannelPlugin, MessageSender};
use vmux_task::{TokioRuntime, TokioRuntimePlugin, TokioTask};

use crate::driver::shutdown_signal::SignalListener;

#[derive(Default, Clone, Copy, Debug)]
pub struct ShutdownSignalPlugin;

impl Plugin for ShutdownSignalPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(AsyncChannelPlugin::message::<ShutdownRequested>())
            .add_systems(Startup, install)
            .add_systems(Update, receive);
    }

    fn finish(&self, app: &mut App) {
        assert!(
            app.is_plugin_added::<TokioRuntimePlugin>(),
            "ShutdownSignalPlugin requires TokioRuntimePlugin"
        );
    }
}

#[derive(Message, Clone, Copy, Debug, Default)]
pub(crate) struct ShutdownRequested;

#[derive(Resource)]
struct ShutdownSignal(#[allow(dead_code)] TokioTask);

fn install(
    mut commands: Commands,
    runtime: Res<TokioRuntime>,
    sender: Res<MessageSender<ShutdownRequested>>,
    #[cfg(not(target_os = "ios"))] winit_wake: Option<Res<bevy_winit::EventLoopProxyWrapper>>,
    job_wake: Option<Res<vmux_ecs::JobWake>>,
) {
    #[cfg(not(target_os = "ios"))]
    let winit_wake = winit_wake.map(|proxy| (**proxy).clone());
    let job_wake = job_wake.map(|wake| wake.0.clone());
    let task = TokioTask::spawn(
        &runtime.handle,
        SignalListener::wait(
            sender.clone(),
            #[cfg(not(target_os = "ios"))]
            winit_wake,
            job_wake,
        ),
    );
    commands.insert_resource(ShutdownSignal(task));
}

fn receive(mut requests: MessageReader<ShutdownRequested>, mut exits: MessageWriter<AppExit>) {
    for _ in requests.read() {
        exits.write(AppExit::Success);
    }
}

#[cfg(test)]
mod tests {
    use bevy_ecs::message::Messages;

    use super::*;

    #[test]
    fn receiving_signal_writes_app_exit_success() {
        let mut app = App::new();
        app.add_plugins((TokioRuntimePlugin::default(), ShutdownSignalPlugin));
        app.update();

        assert!(app.world().contains_resource::<ShutdownSignal>());
        assert!(app.world().resource::<Messages<AppExit>>().is_empty());

        let sender = app
            .world()
            .resource::<MessageSender<ShutdownRequested>>()
            .clone();
        vmux_ecs::channel::MessageSenderOps(&sender)
            .send(ShutdownRequested)
            .unwrap();
        app.update();

        assert_eq!(app.world().resource::<Messages<AppExit>>().len(), 1);
    }
}
