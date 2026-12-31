use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use bevy_ecs::system::Commands;

use crate::host::command::LayoutRequestSet;
use crate::host::swap::SwapSiblings;
use crate::stack::{ActiveTabParam, LayoutFocus};

use super::{
    ArrangeRequest, ArrangementSet, LeafPane, PaneArrangement, PaneSplit, PaneSplitDirection,
};

pub(super) struct ArrangementPlugin;

impl Plugin for ArrangementPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<ArrangeRequest>().add_systems(
            Update,
            (swap, rotate, mirror)
                .chain()
                .in_set(LayoutRequestSet::Handle)
                .in_set(ArrangementSet),
        );
    }
}

fn swap(
    mut reader: PopulatedMessageReader<ArrangeRequest>,
    active_tab: ActiveTabParam,
    focus: LayoutFocus,
    children_q: Query<&Children>,
    leaves: Query<(), LeafPane>,
    parents: Query<&ChildOf>,
    splits: Query<(), With<PaneSplit>>,
    mut commands: Commands,
) {
    for request in reader.read() {
        let arrangement = request.0;
        if !matches!(
            arrangement,
            PaneArrangement::SwapPrevious | PaneArrangement::SwapNext
        ) {
            continue;
        }
        let (_, Some(active), _) = focus.resolve(active_tab.get()) else {
            continue;
        };
        let Ok(parent) = parents.get(active).map(Relationship::get) else {
            continue;
        };
        if !splits.contains(parent) {
            continue;
        }
        let Ok(children) = children_q.get(parent) else {
            continue;
        };
        let pane_positions: Vec<usize> = children
            .iter()
            .enumerate()
            .filter(|(_, entity)| leaves.contains(*entity) || splits.contains(*entity))
            .map(|(index, _)| index)
            .collect();
        let Some(active_index) = pane_positions
            .iter()
            .position(|&position| children[position] == active)
        else {
            continue;
        };
        let pair = if arrangement == PaneArrangement::SwapPrevious {
            active_index
                .checked_sub(1)
                .map(|previous| (active_index, previous))
        } else {
            (active_index + 1 < pane_positions.len()).then(|| (active_index, active_index + 1))
        };
        if let Some((a, b)) = pair {
            commands.queue(SwapSiblings {
                parent,
                kind_positions: pane_positions,
                a,
                b,
            });
        }
    }
}

fn rotate(
    mut reader: PopulatedMessageReader<ArrangeRequest>,
    active_tab: ActiveTabParam,
    focus: LayoutFocus,
    children_q: Query<&Children>,
    leaves: Query<(), LeafPane>,
    mut commands: Commands,
) {
    for request in reader.read() {
        let forward = match request.0 {
            PaneArrangement::RotateForward => true,
            PaneArrangement::RotateBackward => false,
            _ => continue,
        };
        let tab = active_tab.get();
        let (_, Some(_), _) = focus.resolve(tab) else {
            continue;
        };
        let Some(tab) = tab else {
            continue;
        };
        let mut panes = Vec::new();
        let mut pending = vec![tab];
        while let Some(node) = pending.pop() {
            if leaves.contains(node) {
                panes.push(node);
                continue;
            }
            if let Ok(descendants) = children_q.get(node) {
                pending.extend(descendants.iter().rev());
            }
        }
        if panes.len() <= 1 {
            continue;
        }
        let groups: Vec<Vec<Entity>> = panes
            .iter()
            .map(|pane| {
                children_q
                    .get(*pane)
                    .map(|children| children.iter().collect())
                    .unwrap_or_default()
            })
            .collect();
        for group in &groups {
            for child in group {
                commands.entity(*child).remove::<ChildOf>();
            }
        }
        for (index, group) in groups.into_iter().enumerate() {
            let destination = if forward {
                (index + 1) % panes.len()
            } else {
                (index + panes.len() - 1) % panes.len()
            };
            for child in group {
                commands.entity(child).insert(ChildOf(panes[destination]));
            }
        }
    }
}

fn mirror(
    mut reader: PopulatedMessageReader<ArrangeRequest>,
    active_tab: ActiveTabParam,
    focus: LayoutFocus,
    children_q: Query<&Children>,
    splits: Query<&PaneSplit>,
    mut commands: Commands,
) {
    for request in reader.read() {
        let direction = match request.0 {
            PaneArrangement::MirrorHorizontal => Some(PaneSplitDirection::Row),
            PaneArrangement::MirrorVertical => Some(PaneSplitDirection::Column),
            PaneArrangement::MirrorAuto => None,
            _ => continue,
        };
        let tab = active_tab.get();
        let (_, Some(_), _) = focus.resolve(tab) else {
            continue;
        };
        let Some(tab) = tab else {
            continue;
        };
        let mut pending = vec![tab];
        while let Some(root) = pending.pop() {
            let Ok(descendants) = children_q.get(root) else {
                continue;
            };
            for child in descendants.iter().rev() {
                pending.push(child);
            }
            for child in descendants.iter() {
                let Ok(split) = splits.get(child) else {
                    continue;
                };
                if direction.is_none_or(|dir| split.direction == dir)
                    && let Ok(split_children) = children_q.get(child)
                {
                    let reversed: Vec<Entity> = split_children.iter().rev().collect();
                    for entity in &reversed {
                        commands.entity(*entity).remove::<ChildOf>();
                    }
                    for entity in &reversed {
                        commands.entity(*entity).insert(ChildOf(child));
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pane::Pane;
    use crate::tab::Tab;
    use vmux_ecs::Active;

    fn make_app() -> App {
        let mut app = App::new();
        app.add_plugins(ArrangementPlugin);
        app
    }

    #[test]
    fn rotate_moves_each_stack_to_the_next_leaf() {
        let mut app = make_app();
        let tab = app.world_mut().spawn((Tab::default(), Active)).id();
        let left = app.world_mut().spawn((Pane, ChildOf(tab))).id();
        let middle = app.world_mut().spawn((Pane, ChildOf(tab))).id();
        let right = app.world_mut().spawn((Pane, ChildOf(tab))).id();
        let a = app.world_mut().spawn(ChildOf(left)).id();
        let b = app.world_mut().spawn(ChildOf(middle)).id();
        let c = app.world_mut().spawn(ChildOf(right)).id();

        app.world_mut()
            .write_message(ArrangeRequest(PaneArrangement::RotateForward));
        app.update();

        assert_eq!(app.world().get::<ChildOf>(a).unwrap().parent(), middle);
        assert_eq!(app.world().get::<ChildOf>(b).unwrap().parent(), right);
        assert_eq!(app.world().get::<ChildOf>(c).unwrap().parent(), left);
    }

    #[test]
    fn horizontal_mirror_reverses_only_row_splits() {
        let mut app = make_app();
        let tab = app.world_mut().spawn((Tab::default(), Active)).id();
        let row = app
            .world_mut()
            .spawn((
                Pane,
                PaneSplit {
                    direction: PaneSplitDirection::Row,
                },
                ChildOf(tab),
            ))
            .id();
        let left = app.world_mut().spawn((Pane, Active, ChildOf(row))).id();
        let right = app.world_mut().spawn((Pane, ChildOf(row))).id();

        app.world_mut()
            .write_message(ArrangeRequest(PaneArrangement::MirrorHorizontal));
        app.update();

        assert_eq!(
            app.world()
                .get::<Children>(row)
                .unwrap()
                .iter()
                .collect::<Vec<_>>(),
            [right, left]
        );
    }

    #[test]
    fn mirror_reverses_every_split_axis() {
        let mut app = make_app();
        let tab = app.world_mut().spawn((Tab::default(), Active)).id();
        let row = app
            .world_mut()
            .spawn((
                Pane,
                PaneSplit {
                    direction: PaneSplitDirection::Row,
                },
                ChildOf(tab),
            ))
            .id();
        let left = app.world_mut().spawn((Pane, Active, ChildOf(row))).id();
        let column = app
            .world_mut()
            .spawn((
                Pane,
                PaneSplit {
                    direction: PaneSplitDirection::Column,
                },
                ChildOf(row),
            ))
            .id();
        let top = app.world_mut().spawn((Pane, ChildOf(column))).id();
        let bottom = app.world_mut().spawn((Pane, ChildOf(column))).id();

        app.world_mut()
            .write_message(ArrangeRequest(PaneArrangement::MirrorAuto));
        app.update();

        assert_eq!(
            app.world()
                .get::<Children>(row)
                .unwrap()
                .iter()
                .collect::<Vec<_>>(),
            [column, left]
        );
        assert_eq!(
            app.world()
                .get::<Children>(column)
                .unwrap()
                .iter()
                .collect::<Vec<_>>(),
            [bottom, top]
        );
    }
}
