use std::io;
use std::ops::Deref;

use tokio::runtime::Handle;

pub struct SingleWorkerRuntime(vmux_task::TokioRuntime);

impl SingleWorkerRuntime {
    pub fn new() -> io::Result<Self> {
        Ok(Self(vmux_task::TokioRuntime::new()))
    }
}

impl Deref for SingleWorkerRuntime {
    type Target = Handle;

    fn deref(&self) -> &Self::Target {
        &self.0.handle
    }
}
