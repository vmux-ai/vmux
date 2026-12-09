use std::sync::OnceLock;

pub(crate) struct PageReactorDriver;

impl PageReactorDriver {
    pub(crate) fn reactor() -> &'static tokio::runtime::Handle {
        static REACTOR: OnceLock<vmux_task::TokioRuntime> = OnceLock::new();
        vmux_task::TokioRuntimeOps(REACTOR.get_or_init(vmux_task::TokioRuntime::new)).handle()
    }
}
