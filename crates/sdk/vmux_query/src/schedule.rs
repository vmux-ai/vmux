use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{FrameSchedulePlugin, FrameSet};
use vmux_job::JobSet;

use crate::{CacheTagInvalidated, CacheTagRegistry, InvalidateTagRequest};

pub(crate) struct QuerySchedulePlugin;

impl Plugin for QuerySchedulePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(FrameSchedulePlugin)
            .add_message::<InvalidateTagRequest>()
            .add_message::<CacheTagInvalidated>()
            .configure_sets(
                Update,
                (QuerySet::Invalidate, QuerySet::Dispatch)
                    .chain()
                    .in_set(FrameSet::Command)
                    .before(JobSet::Submit),
            )
            .configure_sets(
                Update,
                (QuerySet::Collect, QuerySet::Reconcile, QuerySet::Evict)
                    .chain()
                    .in_set(FrameSet::Reconcile)
                    .after(JobSet::Collect),
            )
            .add_systems(Update, invalidate_tags.in_set(QuerySet::Invalidate));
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

fn invalidate_tags(
    mut requests: MessageReader<InvalidateTagRequest>,
    mut registries: Query<&mut CacheTagRegistry>,
    mut invalidated: MessageWriter<CacheTagInvalidated>,
) {
    for request in requests.read() {
        let Ok(mut registry) = registries.get_mut(request.registry) else {
            continue;
        };
        let entry = registry.generations.entry(request.tag.clone()).or_insert(0);
        *entry = entry.saturating_add(1);
        let generation = *entry;
        invalidated.write(CacheTagInvalidated {
            registry: request.registry,
            tag: request.tag.clone(),
            generation,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::QueryRuntimePlugin;
    use bevy_app::PostUpdate;
    use vmux_ecs::AsyncIoTaskSet;

    #[derive(Resource, Default)]
    struct StageTrace(Vec<&'static str>);

    fn record(label: &'static str) -> impl FnMut(ResMut<StageTrace>) {
        move |mut trace: ResMut<StageTrace>| {
            trace.0.push(label);
        }
    }

    #[test]
    fn query_sets_anchor_onto_command_io_and_reconcile_frame_phases() {
        let mut app = App::new();
        app.add_plugins(QueryRuntimePlugin)
            .init_resource::<StageTrace>()
            .add_systems(PostUpdate, record("project").in_set(FrameSet::Project))
            .add_systems(Update, record("query_evict").in_set(QuerySet::Evict))
            .add_systems(
                Update,
                record("query_reconcile").in_set(QuerySet::Reconcile),
            )
            .add_systems(Update, record("query_collect").in_set(QuerySet::Collect))
            .add_systems(Update, record("io_task").in_set(AsyncIoTaskSet::all()))
            .add_systems(Update, record("job_collect").in_set(JobSet::Collect))
            .add_systems(Update, record("job_submit").in_set(JobSet::Submit))
            .add_systems(Update, record("sync").in_set(FrameSet::Sync))
            .add_systems(Update, record("query_dispatch").in_set(QuerySet::Dispatch))
            .add_systems(
                Update,
                record("query_invalidate").in_set(QuerySet::Invalidate),
            )
            .add_systems(Update, record("input").in_set(FrameSet::Input));

        app.update();

        let trace = &app.world().resource::<StageTrace>().0;
        let pos = |label: &str| {
            trace
                .iter()
                .position(|item| *item == label)
                .unwrap_or_else(|| panic!("missing stage {label}"))
        };
        assert!(pos("input") < pos("query_invalidate"));
        assert!(pos("query_invalidate") < pos("query_dispatch"));
        assert!(pos("query_dispatch") < pos("sync"));
        assert!(pos("sync") < pos("job_submit"));
        assert!(pos("job_submit") < pos("job_collect"));
        assert!(pos("sync") < pos("io_task"));
        assert!(pos("job_collect") < pos("query_collect"));
        assert!(pos("io_task") < pos("query_collect"));
        assert!(pos("query_collect") < pos("query_reconcile"));
        assert!(pos("query_reconcile") < pos("query_evict"));
        assert!(pos("query_evict") < pos("project"));
    }
}
