use std::ffi::{OsStr, OsString};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use bevy_ecs::prelude::*;
use bevy_ecs::query::{QueryData, QueryFilter};
use vmux_ecs::cli::CliInvocation;
use vmux_ecs::{OperationBundle, OperationState, Order};

use super::io::fs::Print;
use super::io::{Flight, Guard, Owner, PendingGuard};
use super::{ReadFilter, ReadRow};
use crate::Settings;
use crate::environment::Environment;

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Stage {
    Admit,
    Step,
}

#[derive(Component)]
pub(super) struct Input {
    pub(super) root: PathBuf,
    pub(super) environment: Environment,
}

#[derive(Component)]
pub(super) struct Root;

#[derive(Component, Clone)]
pub(super) struct Context {
    pub(super) root: PathBuf,
}

#[derive(Component, Default)]
pub(super) struct Sequence(pub(super) u32);

#[derive(Component)]
pub(super) struct Completed(pub(super) Result<u8, String>);

impl From<String> for Completed {
    fn from(error: String) -> Self {
        Self(Err(error))
    }
}

impl From<&str> for Completed {
    fn from(error: &str) -> Self {
        Self(Err(error.to_owned()))
    }
}

#[derive(QueryFilter)]
pub(super) struct ActiveRoot {
    _root: With<Root>,
    _pending: Without<Completed>,
}

#[derive(QueryData)]
#[query_data(mutable)]
pub(super) struct CiStepInvocation {
    pub(super) entity: Entity,
    pub(super) invocation: &'static CliInvocation,
    pub(super) context: &'static Context,
    pub(super) settings: &'static Settings,
    pub(super) sequence: &'static mut Sequence,
}

#[cfg(test)]
#[derive(Component)]
pub(super) struct Emission(pub(super) Vec<u8>);

pub(super) struct PendingRead(pub(super) bool);

impl<T: Component, S: Component> From<(&Query<'_, '_, ReadRow<T>, ReadFilter<S>>, Entity)>
    for PendingRead
{
    fn from((captures, root): (&Query<'_, '_, ReadRow<T>, ReadFilter<S>>, Entity)) -> Self {
        for (owner, parent, _, state, data) in captures {
            if owner.0 == root
                && (parent.parent() != root
                    || *state != OperationState::Succeeded
                    || data.is_none())
            {
                return Self(true);
            }
        }
        Self(false)
    }
}

pub(super) struct LatestRead<'a, T>(pub(super) Option<&'a T>);

impl<'a, T: Component, S: Component> From<(&'a Query<'_, '_, ReadRow<T>, ReadFilter<S>>, Entity)>
    for LatestRead<'a, T>
{
    fn from((captures, root): (&'a Query<'_, '_, ReadRow<T>, ReadFilter<S>>, Entity)) -> Self {
        let mut latest = None;
        for (owner, parent, order, state, data) in captures {
            if owner.0 != root {
                continue;
            }
            if latest
                .as_ref()
                .is_none_or(|(previous, _, _, _)| order.0 > *previous)
            {
                latest = Some((order.0, parent, state, data));
            }
        }
        let Some((_, parent, state, data)) = latest else {
            return Self(None);
        };
        if parent.parent() != root || *state != OperationState::Succeeded {
            return Self(None);
        }
        Self(data)
    }
}

#[derive(Bundle)]
pub(super) struct IoRequest<J: Component, T: Component> {
    job: J,
    guard: PendingGuard,
    flight: Flight,
    owner: Owner,
    parent: ChildOf,
    order: Order,
    slot: T,
    operation: OperationBundle,
}

impl<J: Component, T: Component> From<(Entity, &mut Sequence, J, T)> for IoRequest<J, T> {
    fn from((root, sequence, job, slot): (Entity, &mut Sequence, J, T)) -> Self {
        sequence.0 += 1;
        let pending = Arc::new(AtomicBool::new(true));
        let guard = Arc::new(Guard::new(pending.clone()));
        Self {
            job,
            guard: PendingGuard(guard),
            flight: Flight(pending),
            owner: Owner(root),
            parent: ChildOf(root),
            order: Order(sequence.0),
            slot,
            operation: OperationBundle::try_new("dx.ci.io")
                .unwrap_or_else(|_| OperationBundle::named("dx.ci.io"))
                .running(),
        }
    }
}

#[derive(Bundle)]
pub(super) struct IoEmit<T: Component> {
    request: IoRequest<Print, T>,
    #[cfg(test)]
    emission: Emission,
}

impl<T: Component> From<(Entity, &mut Sequence, Print, T)> for IoEmit<T> {
    fn from((root, sequence, job, slot): (Entity, &mut Sequence, Print, T)) -> Self {
        #[cfg(test)]
        let emission = Emission(job.0.clone());
        Self {
            request: IoRequest::from((root, sequence, job, slot)),
            #[cfg(test)]
            emission,
        }
    }
}

pub(super) struct ForwardArgs<'a>(pub(super) &'a [OsString]);

impl<'a> From<&'a CliInvocation> for ForwardArgs<'a> {
    fn from(invocation: &'a CliInvocation) -> Self {
        Self(
            invocation
                .arguments
                .get("forward")
                .map(Vec::as_slice)
                .unwrap_or_default(),
        )
    }
}

pub(super) struct EnvText(pub(super) String);

impl TryFrom<(&Environment, &str)> for EnvText {
    type Error = String;

    fn try_from((environment, key): (&Environment, &str)) -> Result<Self, String> {
        environment
            .get(key)
            .and_then(OsStr::to_str)
            .filter(|value| !value.is_empty())
            .map(|value| Self(value.to_string()))
            .ok_or_else(|| format!("Missing {key}"))
    }
}
