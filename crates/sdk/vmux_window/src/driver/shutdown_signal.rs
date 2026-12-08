use vmux_ecs::channel::MessageSender;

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
        Self::run_loop(sender, move || {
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

    #[cfg(unix)]
    async fn run_loop(sender: MessageSender<ShutdownRequested>, wake: impl FnOnce()) {
        let mut terminate =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
                .expect("install termination signal");
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = terminate.recv() => {}
        }
        let _ = vmux_ecs::channel::MessageSenderOps(&sender).send(ShutdownRequested);
        wake();
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = terminate.recv() => {}
        }
        std::process::exit(130);
    }

    #[cfg(not(unix))]
    async fn run_loop(sender: MessageSender<ShutdownRequested>, wake: impl FnOnce()) {
        let _ = tokio::signal::ctrl_c().await;
        let _ = vmux_ecs::channel::MessageSenderOps(&sender).send(ShutdownRequested);
        wake();
        let _ = tokio::signal::ctrl_c().await;
        std::process::exit(130);
    }
}
