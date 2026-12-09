pub struct SingleWorkerRuntime(vmux_task::TokioRuntime);

impl SingleWorkerRuntime {
    pub fn new() -> std::io::Result<Self> {
        Ok(Self(vmux_task::TokioRuntime::new()))
    }
}

impl std::ops::Deref for SingleWorkerRuntime {
    type Target = tokio::runtime::Handle;

    fn deref(&self) -> &Self::Target {
        vmux_task::TokioRuntimeOps(&self.0).handle()
    }
}
