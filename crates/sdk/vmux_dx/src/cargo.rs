use std::ffi::OsString;
use std::marker::PhantomData;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{OperationState, Order};

use crate::Settings;
use crate::debug::jobs::ToolOutput;
use crate::debug::{Complete, Failed, Io, Root, Sequence, Stage};
use crate::repository::Checkout;

mod invocation;
mod seed;

pub struct CargoPlugin;

impl bevy_app::Plugin for CargoPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((invocation::InvocationPlugin, seed::SeedPlugin))
            .configure_sets(
                Update,
                (Step::Execute, Step::Seed).chain().in_set(Stage::Decide),
            );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Step {
    Execute,
    Seed,
}

#[derive(Component, Clone)]
#[require(crate::debug::Request, Phase)]
pub struct Run {
    pub arguments: Vec<OsString>,
}

impl Run {
    pub fn new(arguments: &[&str]) -> Self {
        let mut values = Vec::new();
        for argument in arguments {
            values.push(OsString::from(argument));
        }
        Self { arguments: values }
    }
}

#[derive(Component, Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum Phase {
    #[default]
    Start,
    Cache,
    VersionProbe,
    CompilerProbe,
    Execute,
    Scan,
    Versions,
    Hashes,
    Key,
    Inspect,
    Record,
    Done,
}

#[derive(Component)]
pub(crate) struct Slot;

#[derive(Component)]
pub(super) struct ProbeSlot;

#[derive(Component)]
pub(super) struct CargoVersionSlot;

#[derive(Component)]
pub(super) struct RustcVersionSlot;

#[derive(Component)]
pub(super) struct HashesSlot;

#[derive(Component)]
pub(super) struct KeySlot;

#[derive(Component)]
pub(super) struct MarkerSlot;

#[derive(Component)]
pub(super) struct Original(pub(super) Option<OsString>);

#[derive(Component)]
pub(super) struct Directory;

#[derive(Component)]
pub(super) struct Listed;

#[derive(Component)]
pub(super) struct Scanned;

#[derive(Component)]
pub(super) struct Input;

#[derive(Component)]
pub(super) struct Bytes(pub(super) Vec<u8>);

#[derive(Component)]
#[relationship(relationship_target = DirectoryReads)]
pub(super) struct ForDirectory(pub(super) Entity);

#[derive(Component, Default)]
#[relationship_target(relationship = ForDirectory)]
pub(super) struct DirectoryReads(Vec<Entity>);

pub(super) type Requests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Run,
        &'static Checkout,
        &'static mut Settings,
        &'static mut Phase,
        &'static mut Sequence,
    ),
    (With<Root>, Without<Io>, Without<Complete>, Without<Failed>),
>;

pub(super) type Outputs<'w, 's> = Query<
    'w,
    's,
    (
        EntityRef<'static>,
        &'static Order,
        &'static ChildOf,
        &'static OperationState,
    ),
    (
        With<Io>,
        With<ToolOutput>,
        With<Slot>,
        Or<(
            With<CargoVersionSlot>,
            With<RustcVersionSlot>,
            With<HashesSlot>,
            With<KeySlot>,
        )>,
    ),
>;

pub(super) struct OutputText<'a, T>(pub(super) Option<&'a str>, PhantomData<T>);

impl<'a, T: Component> From<(&'a Outputs<'_, '_>, Entity)> for OutputText<'a, T> {
    fn from((captures, owner): (&'a Outputs<'_, '_>, Entity)) -> Self {
        let mut latest = None;
        for (entity, order, parent, state) in captures {
            if parent.parent() != owner
                || *state != OperationState::Succeeded
                || !entity.contains::<T>()
            {
                continue;
            }
            if latest
                .as_ref()
                .is_none_or(|(_, previous)| order.0 > *previous)
            {
                latest = Some((entity, order.0));
            }
        }
        let text = latest.and_then(|(entity, _)| {
            std::str::from_utf8(&entity.get::<ToolOutput>()?.0.stdout).ok()
        });
        Self(text, PhantomData)
    }
}
