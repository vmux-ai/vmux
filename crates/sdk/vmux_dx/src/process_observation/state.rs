use std::ffi::OsString;
use std::path::PathBuf;
use std::process::Output;
use std::sync::Arc;

use bevy_ecs::prelude::*;

use crate::debug::jobs::Guard;
use crate::environment::Environment;
use crate::execution::Failure;

#[derive(Component)]
#[require(Phase)]
pub struct Spec {
    pub context: Entity,
    pub attempt: u64,
}

#[derive(Component, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Phase {
    #[default]
    Processes,
    User,
    Opened,
}

#[derive(Component)]
pub(crate) struct Drained;

#[derive(Component)]
pub(super) struct Failed(pub(super) Failure);

#[derive(Component)]
pub(super) struct Owner(pub(super) Entity);

#[derive(Component)]
pub(super) struct Pid(pub(super) u32);

#[derive(Component)]
pub(super) struct Opened;

#[derive(Component)]
pub(super) struct User(pub(super) String);

#[derive(Component)]
pub(super) struct Submitted;

#[derive(Component)]
pub(super) struct SubmittedParent(pub(super) Entity);

#[derive(Component)]
pub(super) struct Received;

#[derive(Component)]
pub(super) struct ReadOutcome {
    pub(super) result: Result<Output, Failure>,
    pub(super) _guard: Arc<Guard>,
}

#[derive(Component, Clone)]
#[component(immutable)]
pub(super) struct Read {
    pub(super) environment: Environment,
    pub(super) directory: PathBuf,
    pub(super) program: OsString,
    pub(super) arguments: Vec<OsString>,
}
