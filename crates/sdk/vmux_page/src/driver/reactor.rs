use std::sync::OnceLock;

pub(crate) struct PageReactorDriver;

impl PageReactorDriver {
    pub(crate) fn reactor() -> &'static tokio::runtime::Runtime {
        static REACTOR: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
        REACTOR.get_or_init(|| {
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(1)
                .enable_time()
                .thread_name("vmux-page")
                .build()
                .expect("a reactor for a page's timers")
        })
    }
}
