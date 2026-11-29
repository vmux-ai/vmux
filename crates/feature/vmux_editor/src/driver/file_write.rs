use std::path::PathBuf;
use std::time::Instant;

#[derive(Default)]
pub(crate) struct SelfWrites(pub Inputs);

#[derive(Default)]
pub(crate) struct Inputs(Vec<Completed>);

pub(crate) struct Completed {
    pub path: PathBuf,
    pub at: Instant,
}

impl Inputs {
    pub(crate) fn insert(&mut self, path: PathBuf, at: Instant) {
        self.0.push(Completed { path, at });
    }

    pub(crate) fn take(&mut self) -> Vec<Completed> {
        std::mem::take(&mut self.0)
    }
}
