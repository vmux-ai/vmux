use bevy_ecs::prelude::*;

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(super) struct RetryRequested;

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy_time::prelude::*;
    use vmux_contract::layout::surface::SurfaceHandoff;
    use vmux_ecs::PageOpenId;

    use super::*;

    #[test]
    fn cold_session_handoff_times_out_if_the_page_never_paints() {
        let mut world = World::new();
        world.insert_resource(Time::<()>::default());
        let navigation = PageOpenId::new();
        let now = Time::elapsed(world.resource::<Time>());
        let handoff = SurfaceHandoff::from((Vec::new(), navigation, 0, now));

        assert!(
            now + Duration::from_secs(10)
                >= handoff.started_at.saturating_add(SurfaceHandoff::TIMEOUT)
        );
    }
}
