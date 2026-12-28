use std::ffi::OsString;
use std::marker::PhantomData;
use std::str;

use bevy_ecs::prelude::*;
use vmux_ecs::OperationState;

use super::{OutputFilter, OutputRow};
use crate::debug::jobs::ToolOutput;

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

pub(super) struct OutputText<'a, T>(pub(super) Option<&'a str>, PhantomData<T>);

impl<'a, T: Component> From<(&'a Query<'_, '_, OutputRow, OutputFilter>, Entity)>
    for OutputText<'a, T>
{
    fn from((captures, owner): (&'a Query<'_, '_, OutputRow, OutputFilter>, Entity)) -> Self {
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
        let text = latest
            .and_then(|(entity, _)| str::from_utf8(&entity.get::<ToolOutput>()?.0.stdout).ok());
        Self(text, PhantomData)
    }
}
