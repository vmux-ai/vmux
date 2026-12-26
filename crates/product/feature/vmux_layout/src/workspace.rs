use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_reflect::Reflect;
use vmux_ecs::Active;
use vmux_ecs::types::TypesPlugin;

#[vmux_ecs::types(
    WorkspaceTab,
    WorkspaceTabId,
    WorkspaceStack,
    WorkspaceStackId,
    WorkspaceZoomed
)]
pub struct WorkspacePlugin;

impl Plugin for WorkspacePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(TypesPlugin::<Self>::default())
            .add_message::<SelectWorkspaceTab>()
            .add_message::<SelectWorkspaceStack>()
            .add_message::<TogglePaneZoom>()
            .add_message::<WorkspaceTabSelected>()
            .add_message::<WorkspaceStackSelected>()
            .configure_sets(
                Update,
                (WorkspaceSet::Apply, WorkspaceSet::AfterApply).chain(),
            )
            .add_systems(
                Update,
                (select_tab, select_stack, toggle_zoom).in_set(WorkspaceSet::Apply),
            );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WorkspaceSet {
    Apply,
    AfterApply,
}

#[derive(Component, Reflect, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[reflect(Component)]
pub struct WorkspaceTab;

#[derive(Component, Reflect, Clone, Debug, Default, PartialEq, Eq, Hash)]
#[reflect(Component)]
pub struct WorkspaceTabId(pub String);

#[derive(Component, Reflect, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[reflect(Component)]
pub struct WorkspaceStack;

#[derive(Component, Reflect, Clone, Debug, Default, PartialEq, Eq, Hash)]
#[reflect(Component)]
pub struct WorkspaceStackId(pub String);

#[derive(Component, Reflect, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[reflect(Component)]
pub struct WorkspaceZoomed(pub bool);

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct SelectWorkspaceTab {
    pub root: Entity,
    pub tab: Entity,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct SelectWorkspaceStack {
    pub pane: Entity,
    pub stack: Entity,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct TogglePaneZoom {
    pub pane: Entity,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkspaceTabSelected {
    pub root: Entity,
    pub tab: Entity,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkspaceStackSelected {
    pub pane: Entity,
    pub stack: Entity,
}

fn select_tab(
    mut requests: PopulatedMessageReader<SelectWorkspaceTab>,
    tabs: Query<(Entity, &ChildOf), With<WorkspaceTab>>,
    mut selected: MessageWriter<WorkspaceTabSelected>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let Ok((_, parent)) = tabs.get(request.tab) else {
            continue;
        };
        if parent.parent() != request.root {
            continue;
        }
        for (entity, sibling_parent) in &tabs {
            if sibling_parent.parent() != request.root {
                continue;
            }
            if entity == request.tab {
                commands.entity(entity).insert(Active);
            } else {
                commands.entity(entity).remove::<Active>();
            }
        }
        selected.write(WorkspaceTabSelected {
            root: request.root,
            tab: request.tab,
        });
    }
}

fn select_stack(
    mut requests: PopulatedMessageReader<SelectWorkspaceStack>,
    stacks: Query<(Entity, &ChildOf), With<WorkspaceStack>>,
    mut selected: MessageWriter<WorkspaceStackSelected>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let Ok((_, parent)) = stacks.get(request.stack) else {
            continue;
        };
        if parent.parent() != request.pane {
            continue;
        }
        for (entity, sibling_parent) in &stacks {
            if sibling_parent.parent() != request.pane {
                continue;
            }
            if entity == request.stack {
                commands.entity(entity).insert(Active);
            } else {
                commands.entity(entity).remove::<Active>();
            }
        }
        selected.write(WorkspaceStackSelected {
            pane: request.pane,
            stack: request.stack,
        });
    }
}

fn toggle_zoom(
    mut requests: PopulatedMessageReader<TogglePaneZoom>,
    mut panes: Query<Option<&mut WorkspaceZoomed>, With<crate::Pane>>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let Ok(zoomed) = panes.get_mut(request.pane) else {
            continue;
        };
        if let Some(mut zoomed) = zoomed {
            zoomed.0 = !zoomed.0;
        } else {
            commands.entity(request.pane).insert(WorkspaceZoomed(true));
        }
    }
}

#[cfg(test)]
mod tests {
    use vmux_ecs::time::TimePlugin;

    use super::*;

    #[test]
    fn workspace_tab_stack_selection_and_zoom_remain_scoped_to_their_parent() {
        let mut app = App::new();
        app.add_plugins((TimePlugin, WorkspacePlugin));
        let root = app.world_mut().spawn(Name::new("Workspace")).id();
        let tab_a = app
            .world_mut()
            .spawn((
                WorkspaceTab,
                WorkspaceTabId("a".into()),
                Active,
                ChildOf(root),
            ))
            .id();
        let tab_b = app
            .world_mut()
            .spawn((WorkspaceTab, WorkspaceTabId("b".into()), ChildOf(root)))
            .id();
        let pane = app.world_mut().spawn((crate::Pane, ChildOf(tab_b))).id();
        let stack_1 = app
            .world_mut()
            .spawn((
                WorkspaceStack,
                WorkspaceStackId("s1".into()),
                Active,
                ChildOf(pane),
            ))
            .id();
        let stack_2 = app
            .world_mut()
            .spawn((WorkspaceStack, WorkspaceStackId("s2".into()), ChildOf(pane)))
            .id();

        app.world_mut()
            .write_message(SelectWorkspaceTab { root, tab: tab_b });
        app.world_mut().write_message(SelectWorkspaceStack {
            pane,
            stack: stack_2,
        });
        app.world_mut().write_message(TogglePaneZoom { pane });
        app.update();

        assert!(app.world().get::<Active>(tab_a).is_none());
        assert!(app.world().get::<Active>(tab_b).is_some());
        assert!(app.world().get::<Active>(stack_1).is_none());
        assert!(app.world().get::<Active>(stack_2).is_some());
        assert!(app.world().get::<WorkspaceZoomed>(pane).unwrap().0);
    }
}
