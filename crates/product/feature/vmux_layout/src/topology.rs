use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::types::TypesPlugin;

pub use vmux_contract::pane::{
    LeafPane, Pane, PaneId, PaneSize, PaneSplit, PaneSplitDirection, SpawnSeq,
};

use crate::Hierarchy;

#[vmux_ecs::types(Pane, PaneId, PaneSplit, PaneSplitDirection, PaneSize, SpawnSeq)]
struct TopologyTypes;

#[derive(Clone, Copy, Debug)]
pub struct LayoutPlugin {
    pub runtime: bool,
}

impl Default for LayoutPlugin {
    fn default() -> Self {
        Self { runtime: true }
    }
}

impl Plugin for LayoutPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            crate::OverlayPlugin,
            crate::SidePanelPlugin,
            crate::WorkspacePlugin,
            crate::ExternalSurfacePlugin,
            TypesPlugin::<TopologyTypes>::default(),
        ))
        .add_message::<SelectRequest>()
        .add_message::<SelectionChanged>()
        .configure_sets(Update, (PaneSet::Select, PaneSet::AfterSelect).chain())
        .add_systems(Update, select.in_set(PaneSet::Select));
        #[cfg(feature = "host")]
        if self.runtime {
            app.add_plugins(crate::LayoutRuntimePlugin);
        }
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PaneSet {
    Select,
    AfterSelect,
}

#[derive(Message, Clone, Copy)]
pub struct SelectRequest {
    pub root: Entity,
    pub pane: Entity,
}

#[derive(Message, Clone, Copy)]
pub struct SelectionChanged {
    pub root: Entity,
    pub pane: Entity,
}

fn select(
    mut requests: PopulatedMessageReader<SelectRequest>,
    hierarchy: Hierarchy,
    mut accepted: MessageWriter<SelectionChanged>,
    mut commands: Commands,
) {
    for request in requests.read() {
        if !hierarchy.is_leaf(request.pane) || !hierarchy.contains(request.root, request.pane) {
            continue;
        }
        commands.trigger(vmux_ecs::ActivateRequest {
            entity: request.pane,
        });
        accepted.write(SelectionChanged {
            root: request.root,
            pane: request.pane,
        });
    }
}

#[cfg(test)]
mod tests {
    use bevy_ecs::system::SystemState;
    use vmux_ecs::time::TimePlugin;

    use super::*;

    struct Fixture {
        app: App,
        root: Entity,
        other: Entity,
        split: Entity,
        first: Entity,
        second: Entity,
        foreign: Entity,
    }

    impl Fixture {
        fn new() -> Self {
            let mut app = App::new();
            app.add_plugins((
                TimePlugin,
                vmux_ecs::PrimitivesPlugin,
                LayoutPlugin { runtime: false },
            ));
            let root = app.world_mut().spawn(Name::new("First root")).id();
            let other = app.world_mut().spawn(Name::new("Second root")).id();
            let split = app
                .world_mut()
                .spawn((
                    Pane,
                    PaneSplit {
                        direction: PaneSplitDirection::Row,
                    },
                    ChildOf(root),
                ))
                .id();
            let first = app
                .world_mut()
                .spawn((Pane, PaneId("first".into()), ChildOf(split)))
                .id();
            let second = app
                .world_mut()
                .spawn((Pane, PaneId("second".into()), ChildOf(split)))
                .id();
            let foreign = app
                .world_mut()
                .spawn((Pane, PaneId("first".into()), ChildOf(other)))
                .id();
            Self {
                app,
                root,
                other,
                split,
                first,
                second,
                foreign,
            }
        }

        fn select(&mut self, root: Entity, pane: Entity) {
            self.app
                .world_mut()
                .write_message(SelectRequest { root, pane });
            self.app.update();
        }
    }

    #[test]
    fn selection_activates_only_a_current_leaf_inside_its_root() {
        let mut fixture = Fixture::new();
        fixture.select(fixture.root, fixture.foreign);
        fixture.select(fixture.root, fixture.split);
        assert!(
            fixture
                .app
                .world()
                .get::<vmux_ecs::LastActivatedAt>(fixture.foreign)
                .is_none()
        );
        assert!(
            fixture
                .app
                .world_mut()
                .resource_mut::<Messages<SelectionChanged>>()
                .drain()
                .next()
                .is_none()
        );
        fixture.select(fixture.root, fixture.second);
        assert!(
            fixture
                .app
                .world()
                .get::<vmux_ecs::LastActivatedAt>(fixture.second)
                .is_some()
        );
        assert!(
            fixture
                .app
                .world()
                .get::<vmux_ecs::LastActivatedAt>(fixture.first)
                .is_none()
        );
        let selected: Vec<_> = fixture
            .app
            .world_mut()
            .resource_mut::<Messages<SelectionChanged>>()
            .drain()
            .collect();
        assert_eq!(selected.len(), 1);
        assert_eq!(selected[0].pane, fixture.second);
    }

    #[test]
    fn reparenting_before_selection_refuses_the_stale_owner() {
        let mut fixture = Fixture::new();
        fixture.app.world_mut().write_message(SelectRequest {
            root: fixture.root,
            pane: fixture.first,
        });
        fixture
            .app
            .world_mut()
            .entity_mut(fixture.first)
            .insert(ChildOf(fixture.other));
        fixture.app.update();
        assert!(
            fixture
                .app
                .world()
                .get::<vmux_ecs::LastActivatedAt>(fixture.first)
                .is_none()
        );
        assert!(
            fixture
                .app
                .world_mut()
                .resource_mut::<Messages<SelectionChanged>>()
                .drain()
                .next()
                .is_none()
        );
    }

    #[test]
    fn neighbors_do_not_escape_a_scope_or_target_non_pane_children() {
        let mut fixture = Fixture::new();
        let ignored = fixture
            .app
            .world_mut()
            .spawn((Name::new("Metadata"), ChildOf(fixture.split)))
            .id();
        let mut state = SystemState::<Hierarchy>::new(fixture.app.world_mut());
        let hierarchy = state.get(fixture.app.world()).unwrap();
        assert_eq!(
            hierarchy.neighbor_in(fixture.root, fixture.first, PaneSplitDirection::Row, true),
            Some(fixture.second)
        );
        assert_eq!(
            hierarchy.neighbor_in(fixture.root, fixture.second, PaneSplitDirection::Row, true),
            None
        );
        assert_eq!(
            hierarchy.neighbor_in(fixture.first, fixture.first, PaneSplitDirection::Row, true),
            None
        );
        assert_eq!(hierarchy.first_leaf_in(fixture.other, fixture.split), None);
        assert_eq!(
            hierarchy.first_leaf_in(fixture.root, fixture.split),
            Some(fixture.first)
        );
        assert!(!hierarchy.is_leaf(ignored));
    }
}
