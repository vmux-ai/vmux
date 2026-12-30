use std::ops::Deref;

use tokio::runtime::Handle;

pub struct SingleWorkerRuntime(vmux_ecs::AsyncRuntime);

impl Default for SingleWorkerRuntime {
    fn default() -> Self {
        Self(vmux_ecs::AsyncRuntime::new())
    }
}

impl Deref for SingleWorkerRuntime {
    type Target = Handle;

    fn deref(&self) -> &Self::Target {
        &self.0.handle
    }
}
