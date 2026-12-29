use std::marker::PhantomData;

use crate::channel::wire::UiState as UiStateContract;
use bevy_app::{App, Last, Plugin};
use bevy_ecs::prelude::{
    Changed, Commands, Component, Entity, IntoScheduleConfigs, Populated, Resource,
};

use super::{UiStateEmitSet, UiStateWrite};

#[crate::phantom_default]
pub(super) struct UiStateComponentSyncPlugin<S>(PhantomData<fn() -> S>);

#[derive(Resource)]
struct RegisteredUiComponentSync<S>(PhantomData<fn() -> S>);

impl<S> Plugin for UiStateComponentSyncPlugin<S>
where
    S: Component + UiStateContract + PartialEq + Into<S::Update>,
{
    fn build(&self, app: &mut App) {
        if !app
            .world()
            .contains_resource::<RegisteredUiComponentSync<S>>()
        {
            app.insert_resource(RegisteredUiComponentSync::<S>(PhantomData))
                .add_systems(Last, write_changed::<S>.before(UiStateEmitSet));
        }
    }

    fn is_unique(&self) -> bool {
        false
    }
}

fn write_changed<S>(changed: Populated<(Entity, &S), Changed<S>>, mut commands: Commands)
where
    S: Component + UiStateContract + Into<S::Update>,
{
    for (entity, state) in &changed {
        commands.trigger(UiStateWrite::<S>::from_event(entity, state));
    }
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use crate::channel::wire::BinEvent;
    use crate::ui::{UiEmitEvent, UiSurface};
    use bevy_app::{PostUpdate, Update};
    use bevy_ecs::prelude::{Query, ResMut, Resource};
    use rkyv::rancor::Error as RkyvError;

    #[vmux_macro::ui_state(Default, Eq)]
    #[derive(Component)]
    struct SyncPanelState {
        items: Vec<String>,
        count: u32,
        selected: Option<String>,
    }

    type SyncPanelFrame = UiStateFrame<SyncPanelState, <SyncPanelState as UiStateContract>::Update>;

    #[derive(Resource, Default)]
    struct RecordedFrames(Vec<(usize, SyncPanelFrame)>);

    #[derive(Resource, Default)]
    struct WriteCount(usize);

    #[derive(Resource, Default)]
    struct PendingUpdateCount(Option<u32>);

    #[derive(Resource, Default)]
    struct PendingPostUpdateCount(Option<u32>);

    fn record_emit(trigger: On<UiEmitEvent>, mut recorded: ResMut<RecordedFrames>) {
        if trigger.event().id != SyncPanelState::id() {
            return;
        }
        trigger.event().receipt.mark_delivered();
        let bytes = trigger.event().payload.as_ref();
        let frame = rkyv::from_bytes::<SyncPanelFrame, RkyvError>(bytes).expect("decode frame");
        recorded.0.push((bytes.len(), frame));
    }

    fn count_writes(_: On<UiStateWrite<SyncPanelState>>, mut count: ResMut<WriteCount>) {
        count.0 += 1;
    }

    fn mutate_in_update(
        mut pending: ResMut<PendingUpdateCount>,
        mut states: Query<&mut SyncPanelState>,
    ) {
        let Some(next) = pending.0.take() else {
            return;
        };
        for mut state in &mut states {
            state.count = next;
        }
    }

    fn mutate_in_post_update(
        mut pending: ResMut<PendingPostUpdateCount>,
        mut states: Query<&mut SyncPanelState>,
    ) {
        let Some(next) = pending.0.take() else {
            return;
        };
        for mut state in &mut states {
            state.count = next;
        }
    }

    fn sample_state(count: u32) -> SyncPanelState {
        let items = (0..128)
            .map(|index| format!("item-{index:04}-{}", "z".repeat(80)))
            .collect();
        SyncPanelState {
            items,
            count,
            selected: Some("item-0001".to_string()),
        }
    }

    #[test]
    fn from_component_syncs_initial_snapshot_minimal_diffs_and_skips_unchanged() {
        let mut app = App::new();
        app.add_plugins((
            UiIpcPlugin,
            UiStatePlugin::<SyncPanelState>::from_component(),
        ))
        .init_resource::<RecordedFrames>()
        .init_resource::<WriteCount>()
        .init_resource::<PendingUpdateCount>()
        .init_resource::<PendingPostUpdateCount>()
        .add_observer(record_emit)
        .add_observer(count_writes)
        .add_systems(Update, mutate_in_update)
        .add_systems(PostUpdate, mutate_in_post_update);

        let initial = sample_state(1);
        let page = app
            .world_mut()
            .spawn((
                UiSurface::new(
                    "app://sync-panel",
                    "Sync Panel",
                    &[SyncPanelState::PERMISSION],
                ),
                initial.clone(),
            ))
            .id();

        app.update();
        assert_eq!(app.world().resource::<WriteCount>().0, 1);
        let frames = &app.world().resource::<RecordedFrames>().0;
        assert_eq!(frames.len(), 1);
        assert!(frames[0].0 > 10_000);
        assert_eq!(frames[0].1, UiStateFrame::Snapshot(initial.clone()));

        app.update();
        assert_eq!(app.world().resource::<WriteCount>().0, 1);
        assert_eq!(app.world().resource::<RecordedFrames>().0.len(), 1);

        app.world_mut()
            .get_mut::<SyncPanelState>(page)
            .expect("state component")
            .count = 1;
        app.update();
        assert_eq!(app.world().resource::<WriteCount>().0, 2);
        assert_eq!(app.world().resource::<RecordedFrames>().0.len(), 1);

        app.world_mut()
            .get_mut::<SyncPanelState>(page)
            .expect("state component")
            .count = 2;
        app.update();
        let frames = &app.world().resource::<RecordedFrames>().0;
        assert_eq!(frames.len(), 2);
        assert!(
            frames[1].0 < 128,
            "expected minimal delta < 128 bytes, got {} bytes",
            frames[1].0
        );
        let UiStateFrame::Updates(ref updates) = frames[1].1 else {
            panic!("expected updates frame");
        };
        assert_eq!(updates.len(), 1);
        assert!(updates[0].items.is_none());
        assert_eq!(updates[0].count, Some(2));
        assert!(updates[0].selected.is_none());

        app.world_mut().resource_mut::<PendingUpdateCount>().0 = Some(3);
        app.update();
        assert_eq!(app.world().resource::<RecordedFrames>().0.len(), 3);

        app.world_mut().resource_mut::<PendingPostUpdateCount>().0 = Some(4);
        app.update();
        assert_eq!(app.world().resource::<RecordedFrames>().0.len(), 4);
    }

    #[test]
    fn duplicate_from_component_registration_does_not_panic_or_double_write() {
        let mut app = App::new();
        app.add_plugins((
            UiIpcPlugin,
            UiStatePlugin::<SyncPanelState>::default(),
            UiStatePlugin::<SyncPanelState>::from_component(),
            UiStatePlugin::<SyncPanelState>::from_component(),
        ))
        .init_resource::<RecordedFrames>()
        .init_resource::<WriteCount>()
        .add_observer(record_emit)
        .add_observer(count_writes);

        app.world_mut().spawn((
            UiSurface::new("app://dup-sync", "Dup Sync", &[SyncPanelState::PERMISSION]),
            sample_state(7),
        ));

        app.update();
        assert_eq!(app.world().resource::<WriteCount>().0, 1);
        assert_eq!(app.world().resource::<RecordedFrames>().0.len(), 1);
    }
}
