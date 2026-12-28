use std::ffi::OsString;
use std::time::Instant;

use bevy_ecs::prelude::*;

use crate::environment::Environment;
use crate::execution::Failure;
use crate::repository::Checkout;

#[derive(Component)]
pub(crate) struct Compiling(pub Instant);

#[derive(Component)]
pub(crate) struct Waiting;

#[derive(Component)]
pub(crate) struct Checked;

#[derive(EntityEvent)]
pub(crate) struct Requested {
    pub entity: Entity,
    pub checkout: Checkout,
    pub environment: Environment,
}

#[derive(Component)]
#[require(Phase)]
pub(super) struct Bootstrap;

#[derive(Component)]
pub(super) struct Caller(pub(super) Entity);

#[derive(Component)]
pub(super) struct Arguments(pub(super) Vec<OsString>);

#[derive(Component, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Phase {
    #[default]
    Manifest,
    Source,
    Cache,
    Create,
    Guard,
    Acquire,
    Recheck,
    Compile,
    Binary,
    Release,
    Handoff,
}

#[derive(Component)]
pub(super) struct Owner(pub(super) Entity);

#[derive(Component)]
pub(super) struct Io;

#[derive(Component)]
pub(super) struct Submitted;

#[derive(Component)]
pub(super) struct Received;

#[derive(Component)]
pub(super) struct Failed(pub(super) Failure);

#[derive(Component)]
pub(super) struct Complete;

#[derive(Component)]
pub(super) struct Guard;
