use std::marker::PhantomData;

use bevy_app::{App, Plugin, PreUpdate, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::Selected;
use vmux_ecs::page::PageReady;

use crate::layout::stack::FocusedStack;
use crate::workspace::ComputeFocusSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct StackSelectionSet;

#[vmux_ecs::phantom_default]
pub struct StackSelectionBridgePlugin<M, Tag>(PhantomData<fn() -> (M, Tag)>);

impl<M, Tag> Plugin for StackSelectionBridgePlugin<M, Tag>
where
    M: Component,
    Tag: Send + Sync + 'static,
{
    fn build(&self, app: &mut App) {
        app.add_systems(
            PreUpdate,
            (sync_active_view::<M, Tag>, ApplyDeferred)
                .chain()
                .in_set(StackSelectionSet)
                .run_if(
                    any_with_component::<PageReady>.or_else(any_with_component::<Selected<Tag>>),
                ),
        )
        .add_systems(
            Update,
            (sync_active_view::<M, Tag>, ApplyDeferred)
                .chain()
                .after(ComputeFocusSet)
                .in_set(StackSelectionSet)
                .run_if(
                    any_with_component::<PageReady>.or_else(any_with_component::<Selected<Tag>>),
                ),
        );
    }

    fn is_unique(&self) -> bool {
        false
    }
}

fn sync_active_view<M: Component, Tag: Send + Sync + 'static>(
    focus: FocusedStack,
    children: Query<&Children>,
    pages: Query<(), (With<M>, With<PageReady>)>,
    active: Query<Entity, With<Selected<Tag>>>,
    mut commands: Commands,
) {
    let target = focus
        .as_deref()
        .and_then(|focus| focus.stack)
        .and_then(|stack| children.get(stack).ok())
        .and_then(|children| children.iter().find(|entity| pages.contains(*entity)));
    let mut target_active = false;
    for entity in &active {
        if Some(entity) == target {
            target_active = true;
        } else {
            commands.entity(entity).remove::<Selected<Tag>>();
        }
    }
    if let Some(entity) = target.filter(|_| !target_active) {
        commands.entity(entity).insert(Selected::<Tag>::default());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::stack::{ActiveStack, LocalActiveStackBundle};

    #[derive(Component)]
    struct HostedSample;

    struct SampleTag;

    #[test]
    fn stack_selection_bridge_tracks_focused_hosted_page() {
        let mut app = App::new();
        app.add_plugins(StackSelectionBridgePlugin::<HostedSample, SampleTag>::default());
        let stack_a = app.world_mut().spawn_empty().id();
        let stack_b = app.world_mut().spawn_empty().id();
        let page_a = app
            .world_mut()
            .spawn((HostedSample, PageReady, ChildOf(stack_a)))
            .id();
        let page_b = app
            .world_mut()
            .spawn((HostedSample, PageReady, ChildOf(stack_b)))
            .id();
        let active = app
            .world_mut()
            .spawn(LocalActiveStackBundle::from(ActiveStack {
                stack: Some(stack_a),
                ..Default::default()
            }))
            .id();

        app.update();
        assert!(app.world().get::<Selected<SampleTag>>(page_a).is_some());
        assert!(app.world().get::<Selected<SampleTag>>(page_b).is_none());

        app.world_mut()
            .get_mut::<ActiveStack>(active)
            .unwrap()
            .stack = Some(stack_b);
        app.update();
        assert!(app.world().get::<Selected<SampleTag>>(page_a).is_none());
        assert!(app.world().get::<Selected<SampleTag>>(page_b).is_some());
    }
}
