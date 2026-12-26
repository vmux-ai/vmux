use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_job::JobSet;

pub(crate) struct QuerySchedulePlugin;

impl Plugin for QuerySchedulePlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (QuerySet::Invalidate, QuerySet::Dispatch)
                .chain()
                .before(JobSet::Submit),
        )
        .configure_sets(
            Update,
            (QuerySet::Collect, QuerySet::Reconcile, QuerySet::Evict)
                .chain()
                .after(JobSet::Collect),
        );
    }
}

#[vmux_ecs::system_set]
pub enum QuerySet {
    Invalidate,
    Dispatch,
    Collect,
    Reconcile,
    Evict,
}
