use std::marker::PhantomData;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_job::JobPlugin;

use crate::{QueryRuntimePlugin, QuerySet};

pub use types::{
    FetchNextPage, FetchPreviousPage, InfiniteFetchRequest, InfiniteInFlight, InfiniteInvalidate,
    InfinitePageDirection, InfinitePageJob, InfinitePageOutput, InfinitePages, InfiniteQueryClient,
    InfiniteQueryFetch, InfiniteQueryKey,
};

mod systems;
mod types;

#[vmux_ecs::phantom_default]
pub struct InfiniteQueryPlugin<Q: InfiniteQueryFetch>(PhantomData<fn() -> Q>);

impl<Q: InfiniteQueryFetch> Plugin for InfiniteQueryPlugin<Q> {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<QueryRuntimePlugin>() {
            app.add_plugins(QueryRuntimePlugin);
        }
        if app
            .world()
            .contains_resource::<RegisteredInfiniteQuery<Q>>()
        {
            return;
        }
        app.insert_resource(RegisteredInfiniteQuery::<Q>(PhantomData))
            .add_plugins(JobPlugin::<InfinitePageJob<Q>>::default())
            .add_message::<InfiniteFetchRequest<Q>>()
            .add_message::<FetchNextPage<Q>>()
            .add_message::<FetchPreviousPage<Q>>()
            .add_message::<InfiniteInvalidate<Q>>()
            .add_systems(
                Update,
                (systems::invalidate::<Q>, systems::invalidate_by_tag::<Q>)
                    .chain()
                    .in_set(QuerySet::Invalidate),
            )
            .add_systems(
                Update,
                (
                    systems::dispatch_initial::<Q>,
                    systems::fetch_next::<Q>,
                    systems::fetch_previous::<Q>,
                )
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
struct RegisteredInfiniteQuery<Q: InfiniteQueryFetch>(PhantomData<fn() -> Q>);
