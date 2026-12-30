use bevy_app::{App, AppExit, Plugin, Startup, Update};
use bevy_ecs::prelude::{Commands, Message, MessageReader, MessageWriter, Res, Resource};
use vmux_ecs::channel::{AsyncChannelPlugin, MessageSender};
use vmux_ecs::{AsyncRuntime, AsyncRuntimePlugin, AsyncTaskHandle};

use crate::platform::{ShutdownSignalFuture, ShutdownSignalRequest};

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
            app.is_plugin_added::<AsyncRuntimePlugin>(),
            "ShutdownSignalPlugin requires AsyncRuntimePlugin"
        );
    }
}

#[derive(Message, Clone, Copy, Debug, Default)]
pub(crate) struct ShutdownRequested;

#[derive(Resource)]
struct ShutdownSignal {
    _task: AsyncTaskHandle,
}

fn install(
    mut commands: Commands,
    runtime: Res<AsyncRuntime>,
    sender: Res<MessageSender<ShutdownRequested>>,
    #[cfg(not(target_os = "ios"))] winit_wake: Option<Res<bevy_winit::EventLoopProxyWrapper>>,
    job_wake: Option<Res<vmux_ecs::JobWake>>,
) {
    #[cfg(not(target_os = "ios"))]
    let winit_wake = winit_wake.map(|proxy| (**proxy).clone());
    let job_wake = job_wake.map(|wake| wake.0.clone());
    let sender = sender.clone();
    let task = AsyncTaskHandle::from(
        runtime.handle.spawn(
            ShutdownSignalFuture::from(ShutdownSignalRequest {
                sender,
                wake: move || {
                    #[cfg(not(target_os = "ios"))]
                    if let Some(wake) = winit_wake {
                        let _ = wake.send_event(bevy_winit::WinitUserEvent::WakeUp);
                    }
                    if let Some(wake) = job_wake {
                        wake.wake_by_ref();
                    }
                },
            })
            .0,
        ),
    );
    commands.insert_resource(ShutdownSignal { _task: task });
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
        app.add_plugins((AsyncRuntimePlugin::default(), ShutdownSignalPlugin));
        app.update();

        assert!(app.world().contains_resource::<ShutdownSignal>());
        assert!(app.world().resource::<Messages<AppExit>>().is_empty());

        let sender = app
            .world()
            .resource::<MessageSender<ShutdownRequested>>()
            .clone();
        sender.send(ShutdownRequested).unwrap();
        app.update();

        assert_eq!(app.world().resource::<Messages<AppExit>>().len(), 1);
    }
}
