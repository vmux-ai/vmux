use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use vmux_command::{CommandBindingPlugin, CommandDispatch};
use vmux_ecs::CreatedAt;

use super::restore::{Claimed, RestoreAdmissionSet, RestoreIntent, RestoreRequest};
use super::topology;
use crate::host::command::LayoutRequestSet;
use crate::space::{CurrentSpace, Space, SpaceId};
use crate::stack::ActiveTabParam;

pub(super) struct ReopenPlugin;

impl Plugin for ReopenPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(CommandBindingPlugin::<StackReopenBinding>::default())
            .add_message::<ReopenClosedPage>()
            .add_observer(issue)
            .add_systems(
                Update,
                (start, ApplyDeferred, finish, ApplyDeferred)
                    .chain()
                    .in_set(RestoreAdmissionSet)
                    .in_set(LayoutRequestSet::Handle),
            );
    }
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ReopenClosedPage;

#[vmux_command::command]
struct StackReopenBinding;

fn issue(
    trigger: On<CommandDispatch>,
    registered: Query<(), With<StackReopenBinding>>,
    mut requests: MessageWriter<ReopenClosedPage>,
) {
    if registered.contains(trigger.event().command) {
        requests.write(ReopenClosedPage);
    }
}

#[derive(Component)]
struct PendingReopen {
    handled: Arc<AtomicBool>,
    candidate: Option<(Entity, String)>,
}

#[derive(SystemParam)]
struct ReopenLayout<'w, 's> {
    active_tab: ActiveTabParam<'w, 's>,
    focus: crate::stack::LayoutFocus<'w, 's>,
    surfaces: crate::hosted_page::StackSurface<'w, 's>,
    item_history: Query<'w, 's, &'static vmux_ecs::page::PageItemHistory>,
    window_hierarchy: crate::window::WindowHierarchy<'w, 's>,
    spaces: Query<'w, 's, (Entity, &'static SpaceId), With<Space>>,
    any_space: Query<'w, 's, Entity, With<Space>>,
    current_space: Query<'w, 's, Entity, With<CurrentSpace>>,
    focused_window: crate::window::FocusedWindow<'w, 's>,
    primary_window: Query<'w, 's, Entity, With<PrimaryWindow>>,
}

impl ReopenLayout<'_, '_> {
    fn target(&self, root: Entity, space_id: &str) -> Option<RestoreIntent> {
        let focused_window = self.focused_window.entity();
        let origin_space = self
            .spaces
            .iter()
            .filter(|(_, id)| id.0 == space_id)
            .find(|(space, _)| {
                focused_window
                    .is_some_and(|focused| self.window_hierarchy.get(*space) == Some(focused))
            })
            .or_else(|| self.spaces.iter().find(|(_, id)| id.0 == space_id))
            .map(|(entity, _)| entity);
        let space = origin_space
            .or_else(|| {
                self.current_space
                    .iter()
                    .find(|entity| self.any_space.contains(*entity))
            })
            .or_else(|| self.any_space.iter().next())?;
        let bound_window = self.window_hierarchy.get(space);
        let window = bound_window
            .or(focused_window)
            .or_else(|| self.primary_window.single().ok())?;
        Some(RestoreIntent {
            root,
            space,
            origin_matches: origin_space == Some(space),
            window,
            window_bound: bound_window.is_some(),
        })
    }
}

#[derive(SystemParam)]
struct ReopenRequest<'w, 's> {
    reader: MessageReader<'w, 's, ReopenClosedPage>,
    archived: Query<
        'w,
        's,
        (Entity, &'static CreatedAt, &'static topology::Origin),
        (
            With<topology::Root>,
            Without<Claimed>,
            Without<topology::InvalidTopology>,
        ),
    >,
    layout: ReopenLayout<'w, 's>,
}

fn start(mut params: ReopenRequest, mut commands: Commands) {
    if params.reader.read().count() == 0 {
        return;
    }
    let candidate = params
        .archived
        .iter()
        .max_by_key(|(root, closed_at, _)| (closed_at.0, root.to_bits()))
        .map(|(root, closed_at, origin)| (root, closed_at.0, origin.space_id.clone()));
    let latest = candidate.as_ref().map_or(0, |(_, closed_at, _)| *closed_at);
    let (_, _, stack) = params.layout.focus.resolve(params.layout.active_tab.get());
    let item_page = stack
        .and_then(|stack| params.layout.surfaces.current(stack))
        .filter(|page| {
            params
                .layout
                .item_history
                .get(*page)
                .is_ok_and(|history| history.closed_at >= latest)
        });
    if let Some(page) = item_page {
        let request = vmux_ecs::page::ReopenItemRequest::new(page, latest);
        let handled = Arc::clone(&request.handled);
        commands.trigger(request);
        commands.spawn(PendingReopen {
            handled,
            candidate: candidate.map(|(root, _, space_id)| (root, space_id)),
        });
        return;
    }
    let Some((root, _, space_id)) = candidate else {
        return;
    };
    let Some(target) = params.layout.target(root, &space_id) else {
        return;
    };
    let operation = commands
        .spawn((
            Name::new("Restore archived layout"),
            vmux_ecs::OperationBundle::try_new("archive.restore").unwrap(),
            vmux_ecs::OperationRetained,
        ))
        .id();
    commands.trigger(RestoreRequest {
        operation,
        root,
        space: target.space,
        window: target.window,
        origin_matches: target.origin_matches,
        window_bound: target.window_bound,
    });
}

fn finish(pending: Query<(Entity, &PendingReopen)>, layout: ReopenLayout, mut commands: Commands) {
    for (entity, reopen) in &pending {
        commands.entity(entity).despawn();
        if reopen.handled.load(Ordering::Acquire) {
            continue;
        }
        let Some((root, space_id)) = &reopen.candidate else {
            continue;
        };
        let Some(target) = layout.target(*root, space_id) else {
            continue;
        };
        let operation = commands
            .spawn((
                Name::new("Restore archived layout"),
                vmux_ecs::OperationBundle::try_new("archive.restore").unwrap(),
                vmux_ecs::OperationRetained,
            ))
            .id();
        commands.trigger(RestoreRequest {
            operation,
            root: *root,
            space: target.space,
            window: target.window,
            origin_matches: target.origin_matches,
            window_bound: target.window_bound,
        });
    }
}
