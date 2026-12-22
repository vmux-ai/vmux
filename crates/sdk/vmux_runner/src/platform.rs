use std::future::Future;

pub(crate) struct Host;

pub(crate) trait RunnerPlatform {
    fn wait_os_signal() -> impl Future<Output = ()> + Send;
}

#[cfg(unix)]
impl RunnerPlatform for Host {
    async fn wait_os_signal() {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut sigterm) => {
                tokio::select! {
                    _ = tokio::signal::ctrl_c() => {}
                    _ = sigterm.recv() => {}
                }
            }
            Err(error) => {
                tracing::warn!(%error, "failed to install SIGTERM handler, waiting for Ctrl-C");
                let _ = tokio::signal::ctrl_c().await;
            }
        }
    }
}

#[cfg(not(unix))]
impl RunnerPlatform for Host {
    async fn wait_os_signal() {
        let _ = tokio::signal::ctrl_c().await;
    }
}
