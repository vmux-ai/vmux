use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_reflect::prelude::*;
use bevy_transform::prelude::*;
use vmux_contract::store::WorkspaceStoredPlugin;
use vmux_ecs::{LastActivatedAt, UnixMillis};
use vmux_flex::prelude::*;
use vmux_manifest::command::CommandMessagePlugin;
use vmux_store::Save;

use crate::host::command::LayoutRequestSet;
use crate::stack::{ActiveTabParam, LayoutFocus};

#[cfg(test)]
use super::PaneSplitBundle;
use super::{ArrangementSet, Pane, PaneSize, PaneSplit, PaneSplitDirection, Zoomed};

pub(super) struct PresetPlugin;

impl Plugin for PresetPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(CommandMessagePlugin {
            registrations: &[
                ApplyLayoutPresetRequest::COMMAND_MESSAGE,
                NextLayoutPresetRequest::COMMAND_MESSAGE,
            ],
        })
        .register_type::<PaneLayoutPreset>()
        .add_plugins(WorkspaceStoredPlugin::<TabLayoutPreset>::default())
        .add_message::<ApplyLayoutPresetRequest>()
        .add_message::<NextLayoutPresetRequest>()
        .add_message::<RebuildPreset>()
        .add_systems(
            Update,
            (select, rebuild)
                .chain()
                .in_set(LayoutRequestSet::Handle)
                .in_set(ArrangementSet),
        );
    }
}

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Reflect, serde::Serialize, serde::Deserialize,
)]
#[type_path = "vmux_desktop::layout::pane"]
pub enum PaneLayoutPreset {
    #[default]
    EvenHorizontal,
    EvenVertical,
    MainHorizontal,
    MainVertical,
    Tiled,
}

#[derive(Component, Reflect, Default, Clone, Copy, Debug, PartialEq, Eq)]
#[reflect(Component)]
#[type_path = "vmux_desktop::layout::pane"]
#[require(Save)]
pub struct TabLayoutPreset {
    pub preset: PaneLayoutPreset,
}

#[vmux_manifest::command::command(
    "layout_even_horizontal" => Self { preset: PaneLayoutPreset::EvenHorizontal },
    "layout_even_vertical" => Self { preset: PaneLayoutPreset::EvenVertical },
    "layout_main_horizontal" => Self { preset: PaneLayoutPreset::MainHorizontal },
    "layout_main_vertical" => Self { preset: PaneLayoutPreset::MainVertical },
    "layout_tiled" => Self { preset: PaneLayoutPreset::Tiled },
)]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ApplyLayoutPresetRequest {
    pub preset: PaneLayoutPreset,
}

#[vmux_manifest::command::command("next_layout")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct NextLayoutPresetRequest;

#[derive(Message, Clone, Copy)]
struct RebuildPreset {
    tab: Entity,
    preset: PaneLayoutPreset,
}

fn select(
    mut apply_requests: MessageReader<ApplyLayoutPresetRequest>,
    mut next_requests: MessageReader<NextLayoutPresetRequest>,
    active_tab: ActiveTabParam,
    presets: Query<&TabLayoutPreset>,
    mut rebuilds: MessageWriter<RebuildPreset>,
    mut commands: Commands,
) {
    let mut requested: Option<PaneLayoutPreset> = None;
    let mut current = active_tab
        .get()
        .and_then(|tab| presets.get(tab).ok())
        .map(|p| p.preset);
    for request in apply_requests.read() {
        requested = Some(request.preset);
        current = Some(request.preset);
    }
    for _ in next_requests.read() {
        let next = match current {
            None => PaneLayoutPreset::EvenHorizontal,
            Some(PaneLayoutPreset::EvenHorizontal) => PaneLayoutPreset::EvenVertical,
            Some(PaneLayoutPreset::EvenVertical) => PaneLayoutPreset::MainHorizontal,
            Some(PaneLayoutPreset::MainHorizontal) => PaneLayoutPreset::MainVertical,
            Some(PaneLayoutPreset::MainVertical) => PaneLayoutPreset::Tiled,
            Some(PaneLayoutPreset::Tiled) => PaneLayoutPreset::EvenHorizontal,
        };
        requested = Some(next);
        current = Some(next);
    }
    if let (Some(preset), Some(tab)) = (requested, active_tab.get()) {
        commands.entity(tab).insert(TabLayoutPreset { preset });
        rebuilds.write(RebuildPreset { tab, preset });
    }
}

fn rebuild(
    mut rebuilds: PopulatedMessageReader<RebuildPreset>,
    focus: LayoutFocus,
    nodes: Query<(Option<&Children>, Has<PaneSplit>)>,
    settings: Query<&crate::settings::LayoutSettings>,
    mut commands: Commands,
) {
    let gap = settings
        .iter()
        .next()
        .map_or(crate::event::PANE_GAP_PX, |s| s.pane.gap);
    for &RebuildPreset { tab, preset } in rebuilds.read() {
        let leaves = focus.leaves(tab);
        if leaves.len() <= 1 {
            continue;
        }
        commands.entity(tab).remove::<Zoomed>();
        let (mut old_splits, mut stack) = (Vec::new(), vec![tab]);
        while let Some(node) = stack.pop() {
            if let Ok((Some(list), _)) = nodes.get(node) {
                for child in list.iter() {
                    if nodes.get(child).is_ok_and(|(_, is_split)| is_split) {
                        old_splits.push(child);
                        stack.push(child);
                    }
                }
            }
        }
        let (root_dir, groups): (
            PaneSplitDirection,
            Vec<(Option<PaneSplitDirection>, Vec<(Entity, f32)>)>,
        ) = match preset {
            PaneLayoutPreset::EvenHorizontal | PaneLayoutPreset::EvenVertical => (
                if preset == PaneLayoutPreset::EvenHorizontal {
                    PaneSplitDirection::Row
                } else {
                    PaneSplitDirection::Column
                },
                vec![(None, leaves.iter().map(|&l| (l, 1.0)).collect())],
            ),
            PaneLayoutPreset::MainHorizontal | PaneLayoutPreset::MainVertical => {
                let (p, s) = if preset == PaneLayoutPreset::MainHorizontal {
                    (PaneSplitDirection::Column, PaneSplitDirection::Row)
                } else {
                    (PaneSplitDirection::Row, PaneSplitDirection::Column)
                };
                let rest: Vec<_> = leaves[1..].iter().map(|&l| (l, 1.0)).collect();
                if leaves.len() == 2 {
                    (p, vec![(None, vec![(leaves[0], 1.5), (leaves[1], 1.0)])])
                } else {
                    (p, vec![(None, vec![(leaves[0], 1.5)]), (Some(s), rest)])
                }
            }
            PaneLayoutPreset::Tiled => {
                let cols = (leaves.len() as f32).sqrt().ceil() as usize;
                let rows = leaves.len().div_ceil(cols);
                let dir = if rows <= 1 {
                    PaneSplitDirection::Row
                } else {
                    PaneSplitDirection::Column
                };
                let groups = leaves
                    .chunks(cols)
                    .map(|c| {
                        let sub = (rows > 1 && c.len() > 1).then_some(PaneSplitDirection::Row);
                        (sub, c.iter().map(|&l| (l, 1.0)).collect())
                    })
                    .collect();
                (dir, groups)
            }
        };
        let spawn_split =
            |commands: &mut Commands, parent: Entity, direction: PaneSplitDirection| {
                let mut node = super::PaneSplitNode::from((direction, 1.0, gap)).0;
                node.min_height = Val::Px(0.0);
                let split = (Pane, PaneSplit { direction }, PaneSize { flex_grow: 1.0 });
                let visual = (Transform::default(), Visibility::default(), node);
                let ts = LastActivatedAt(UnixMillis::now().0);
                commands.spawn((split, visual, ts, ChildOf(parent))).id()
            };
        let root = spawn_split(&mut commands, tab, root_dir);
        for (sub_dir, members) in groups {
            let parent = sub_dir.map_or(root, |dir| spawn_split(&mut commands, root, dir));
            for (leaf, flex_grow) in members {
                let node = Node {
                    flex_grow,
                    flex_basis: Val::Px(0.0),
                    align_items: AlignItems::Stretch,
                    justify_content: JustifyContent::Stretch,
                    ..Default::default()
                };
                commands
                    .entity(leaf)
                    .insert((ChildOf(parent), PaneSize { flex_grow }, node));
            }
        }
        for old_split in old_splits {
            commands.entity(old_split).despawn();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pane::PaneBundle;
    use crate::space::Space;
    use crate::stack::StackBundle;
    use crate::tab::TabBundle;
    use vmux_ecs::Active;

    fn setup_four_panes() -> (App, Entity, [Entity; 4]) {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            PresetPlugin,
        ));
        let space = app.world_mut().spawn((Space, Active)).id();
        let tab = app
            .world_mut()
            .spawn((
                TabBundle::default(),
                Active,
                LastActivatedAt(1),
                ChildOf(space),
            ))
            .id();
        let root = app
            .world_mut()
            .spawn((
                PaneSplitBundle::from(PaneSplitDirection::Row),
                LastActivatedAt(1),
                ChildOf(tab),
            ))
            .id();
        let mut leaves = [Entity::PLACEHOLDER; 4];
        for (i, slot) in leaves.iter_mut().enumerate() {
            let pane = app
                .world_mut()
                .spawn((
                    PaneBundle::default(),
                    LastActivatedAt(i as i64 + 1),
                    ChildOf(root),
                ))
                .id();
            app.world_mut()
                .spawn((StackBundle::default(), LastActivatedAt(1), ChildOf(pane)));
            *slot = pane;
        }
        (app, tab, leaves)
    }

    #[test]
    fn next_layout_cycles_through_all_five_presets() {
        let (mut app, tab, leaves) = setup_four_panes();
        let expected = [
            PaneLayoutPreset::EvenHorizontal,
            PaneLayoutPreset::EvenVertical,
            PaneLayoutPreset::MainHorizontal,
            PaneLayoutPreset::MainVertical,
            PaneLayoutPreset::Tiled,
            PaneLayoutPreset::EvenHorizontal,
        ];
        for preset in expected {
            app.world_mut().write_message(NextLayoutPresetRequest);
            app.update();
            assert_eq!(
                app.world().get::<TabLayoutPreset>(tab).unwrap().preset,
                preset
            );
            for leaf in leaves {
                assert!(app.world().get::<Pane>(leaf).is_some());
            }
        }
    }

    #[test]
    fn tiled_preset_arranges_four_panes_in_two_by_two_grid() {
        let (mut app, tab, leaves) = setup_four_panes();
        app.world_mut().write_message(ApplyLayoutPresetRequest {
            preset: PaneLayoutPreset::Tiled,
        });
        app.update();

        let tab_children: Vec<Entity> = app.world().get::<Children>(tab).unwrap().iter().collect();
        assert_eq!(tab_children.len(), 1);
        let root = tab_children[0];
        assert_eq!(
            app.world().get::<PaneSplit>(root).unwrap().direction,
            PaneSplitDirection::Column
        );
        let rows: Vec<Entity> = app.world().get::<Children>(root).unwrap().iter().collect();
        assert_eq!(rows.len(), 2);
        for (row_idx, row) in rows.iter().enumerate() {
            assert_eq!(
                app.world().get::<PaneSplit>(*row).unwrap().direction,
                PaneSplitDirection::Row
            );
            let cols: Vec<Entity> = app.world().get::<Children>(*row).unwrap().iter().collect();
            assert_eq!(cols, vec![leaves[row_idx * 2], leaves[row_idx * 2 + 1]]);
        }
    }

    #[test]
    fn main_vertical_gives_main_pane_larger_weight_and_stacks_rest_in_column() {
        let (mut app, tab, leaves) = setup_four_panes();
        app.world_mut().write_message(ApplyLayoutPresetRequest {
            preset: PaneLayoutPreset::MainVertical,
        });
        app.update();

        let root = app.world().get::<Children>(tab).unwrap()[0];
        assert_eq!(
            app.world().get::<PaneSplit>(root).unwrap().direction,
            PaneSplitDirection::Row
        );
        let children: Vec<Entity> = app.world().get::<Children>(root).unwrap().iter().collect();
        assert_eq!(children.len(), 2);
        assert_eq!(children[0], leaves[0]);
        assert!(app.world().get::<PaneSize>(leaves[0]).unwrap().flex_grow > 1.0);
        assert_eq!(
            app.world().get::<PaneSplit>(children[1]).unwrap().direction,
            PaneSplitDirection::Column
        );
    }
}
