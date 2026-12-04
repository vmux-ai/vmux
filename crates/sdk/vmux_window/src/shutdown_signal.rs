use std::sync::{Mutex, mpsc};

use bevy_app::{App, AppExit, Plugin, Startup, Update};
use bevy_ecs::prelude::{Commands, MessageWriter, Res, Resource};

use crate::driver::shutdown_signal::SignalListener;

#[derive(Default, Clone, Copy, Debug)]
pub struct ShutdownSignalPlugin;

impl Plugin for ShutdownSignalPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, install)
            .add_systems(Update, receive);
    }
}

#[derive(Resource)]
struct ShutdownSignal(Mutex<mpsc::Receiver<()>>);

fn install(
    mut commands: Commands,
    #[cfg(not(target_os = "ios"))] winit_wake: Option<Res<bevy_winit::EventLoopProxyWrapper>>,
    job_wake: Option<Res<vmux_ecs::JobWake>>,
) {
    #[cfg(not(target_os = "ios"))]
    let winit_wake = winit_wake.map(|proxy| (**proxy).clone());
    let job_wake = job_wake.map(|wake| wake.0.clone());
    let receiver = SignalListener::spawn(
        #[cfg(not(target_os = "ios"))]
        winit_wake,
        job_wake,
    );
    commands.insert_resource(ShutdownSignal(Mutex::new(receiver)));
}

fn receive(signal: Option<Res<ShutdownSignal>>, mut exits: MessageWriter<AppExit>) {
    let Some(signal) = signal else {
        return;
    };
    if signal
        .0
        .lock()
        .is_ok_and(|receiver| receiver.try_recv().is_ok())
    {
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
        app.add_plugins(ShutdownSignalPlugin);
        app.update();

        assert!(app.world().contains_resource::<ShutdownSignal>());
        assert!(app.world().resource::<Messages<AppExit>>().is_empty());

        let (sender, receiver) = mpsc::channel();
        app.insert_resource(ShutdownSignal(Mutex::new(receiver)));
        sender.send(()).unwrap();
        app.update();

        assert_eq!(app.world().resource::<Messages<AppExit>>().len(), 1);
    }
}
