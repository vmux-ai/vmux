use tokio::runtime::{Builder, Runtime};

pub(crate) struct TokioRuntimeDriver;

impl TokioRuntimeDriver {
    pub(crate) fn build() -> Runtime {
        Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("failed to build Tokio runtime")
    }
}
