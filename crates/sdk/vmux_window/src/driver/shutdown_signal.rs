use std::sync::mpsc;

pub(crate) struct SignalListener;

impl SignalListener {
    pub(crate) fn spawn(
        #[cfg(not(target_os = "ios"))] winit_wake: Option<
            bevy_winit::EventLoopProxy<bevy_winit::WinitUserEvent>,
        >,
        job_wake: Option<std::task::Waker>,
    ) -> mpsc::Receiver<()> {
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("create shutdown signal runtime");
            runtime.block_on(Self::run_loop(sender, move || {
                #[cfg(not(target_os = "ios"))]
                if let Some(wake) = winit_wake {
                    let _ = wake.send_event(bevy_winit::WinitUserEvent::WakeUp);
                }
                if let Some(wake) = job_wake {
                    wake.wake_by_ref();
                }
            }));
        });
        receiver
    }

    #[cfg(unix)]
    async fn run_loop(sender: mpsc::Sender<()>, wake: impl FnOnce()) {
        let mut terminate =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
                .expect("install termination signal");
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = terminate.recv() => {}
        }
        let _ = sender.send(());
        wake();
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = terminate.recv() => {}
        }
        std::process::exit(130);
    }

    #[cfg(not(unix))]
    async fn run_loop(sender: mpsc::Sender<()>, wake: impl FnOnce()) {
        let _ = tokio::signal::ctrl_c().await;
        let _ = sender.send(());
        wake();
        let _ = tokio::signal::ctrl_c().await;
        std::process::exit(130);
    }
}
