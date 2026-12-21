use vmux_ecs::channel::MessageSender;

use crate::platform::{Host, WindowPlatform};
use crate::shutdown_signal::ShutdownRequested;

pub(crate) struct SignalListener;

impl SignalListener {
    pub(crate) async fn wait(
        sender: MessageSender<ShutdownRequested>,
        #[cfg(not(target_os = "ios"))] winit_wake: Option<
            bevy_winit::EventLoopProxy<bevy_winit::WinitUserEvent>,
        >,
        job_wake: Option<std::task::Waker>,
    ) {
        Host::run_shutdown_signal_loop(sender, move || {
            #[cfg(not(target_os = "ios"))]
            if let Some(wake) = winit_wake {
                let _ = wake.send_event(bevy_winit::WinitUserEvent::WakeUp);
            }
            if let Some(wake) = job_wake {
                wake.wake_by_ref();
            }
        })
        .await;
    }
}
