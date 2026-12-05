pub struct SingleWorkerRuntime(Option<tokio::runtime::Runtime>);

impl SingleWorkerRuntime {
    pub fn new() -> std::io::Result<Self> {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .map(|runtime| Self(Some(runtime)))
    }
}

impl std::ops::Deref for SingleWorkerRuntime {
    type Target = tokio::runtime::Runtime;

    fn deref(&self) -> &Self::Target {
        self.0.as_ref().expect("owned single-worker runtime")
    }
}

impl Drop for SingleWorkerRuntime {
    fn drop(&mut self) {
        if let Some(runtime) = self.0.take() {
            runtime.shutdown_background();
        }
    }
}
