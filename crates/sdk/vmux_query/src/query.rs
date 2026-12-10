use std::marker::PhantomData;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_job::JobPlugin;

use crate::{QueryRuntimePlugin, QuerySet};

pub use types::{
    QueryCancelRequest, QueryClient, QueryFetch, QueryFetchRequest, QueryGcDeadline, QueryInFlight,
    QueryInvalidate, QueryJob, QueryKey, QueryRetryAt, QuerySnapshot,
};

mod systems;
mod types;

#[vmux_ecs::phantom_default]
pub struct QueryPlugin<Q: QueryFetch>(PhantomData<fn() -> Q>);

impl<Q: QueryFetch> Plugin for QueryPlugin<Q> {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<QueryRuntimePlugin>() {
            app.add_plugins(QueryRuntimePlugin);
        }
        if app.world().contains_resource::<RegisteredQuery<Q>>() {
            return;
        }
        app.insert_resource(RegisteredQuery::<Q>(PhantomData))
            .add_plugins(JobPlugin::<QueryJob<Q>>::default())
            .add_message::<QueryFetchRequest<Q>>()
            .add_message::<QueryCancelRequest<Q>>()
            .add_message::<QueryInvalidate<Q>>()
            .add_systems(
                Update,
                (
                    systems::invalidate::<Q>,
                    systems::invalidate_by_tag::<Q>,
                    systems::cancel::<Q>,
                )
                    .chain()
                    .in_set(QuerySet::Invalidate),
            )
            .add_systems(
                Update,
                (systems::dispatch::<Q>, systems::retry_due::<Q>)
                    .chain()
                    .in_set(QuerySet::Dispatch),
            )
            .add_systems(Update, systems::collect::<Q>.in_set(QuerySet::Collect))
            .add_systems(Update, systems::evict::<Q>.in_set(QuerySet::Evict));
    }

    fn is_unique(&self) -> bool {
        false
    }
}

#[derive(Resource)]
struct RegisteredQuery<Q: QueryFetch>(PhantomData<fn() -> Q>);
