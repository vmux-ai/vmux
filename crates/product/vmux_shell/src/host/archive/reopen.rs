use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_window::PrimaryWindow;
use vmux_ecs::CreatedAt;
use vmux_ecs::page::{PageItemHistory, ReopenItemRequest};
use vmux_manifest::command::{CommandBindingPlugin, CommandDispatch};

use super::restore::{Claimed, RestoreAdmissionSet, RestoreIntent, RestoreRequest};
use super::topology;
use crate::host::command::LayoutRequestSet;
use crate::space::{CurrentSpace, Space, SpaceId};
use crate::stack::ActiveTabParam;

pub(super) struct ReopenPlugin;

impl Plugin for ReopenPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(CommandBindingPlugin {
            registrations: &[StackReopenBinding::COMMAND_BINDING],
        })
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

#[vmux_manifest::command::command]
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

fn start(
    mut reader: PopulatedMessageReader<ReopenClosedPage>,
    archived: Query<
        (Entity, &CreatedAt, &topology::Origin),
        (
            With<topology::Root>,
            Without<Claimed>,
            Without<topology::InvalidTopology>,
        ),
    >,
    active_tab: ActiveTabParam,
    focus: crate::stack::LayoutFocus,
    surfaces: crate::hosted_page::StackSurface,
    item_history: Query<&PageItemHistory>,
    mut commands: Commands,
) {
    reader.clear();
    let candidate = archived
        .iter()
        .max_by_key(|(root, closed_at, _)| (closed_at.0, root.to_bits()))
        .map(|(root, closed_at, origin)| (root, closed_at.0, origin.space_id.clone()));
    let latest = candidate.as_ref().map_or(0, |(_, closed_at, _)| *closed_at);
    let (_, _, stack) = focus.resolve(active_tab.get());
    let item_page = stack
        .and_then(|stack| surfaces.current(stack))
        .filter(|page| {
            item_history
                .get(*page)
                .is_ok_and(|history| history.closed_at >= latest)
        });
    if let Some(page) = item_page {
        let request = ReopenItemRequest::new(page, latest);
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
    commands.spawn(PendingReopen {
        handled: Arc::new(AtomicBool::new(false)),
        candidate: Some((root, space_id)),
    });
}

fn finish(
    pending: Populated<(Entity, &PendingReopen)>,
    window_hierarchy: crate::window::WindowHierarchy,
    spaces: Query<(Entity, Option<&SpaceId>, Has<CurrentSpace>), With<Space>>,
    focused_window: crate::window::FocusedWindow,
    primary_window: Query<Entity, With<PrimaryWindow>>,
    mut commands: Commands,
) {
    for (entity, reopen) in &pending {
        commands.entity(entity).despawn();
        if reopen.handled.load(Ordering::Acquire) {
            continue;
        }
        let Some((root, space_id)) = &reopen.candidate else {
            continue;
        };
        let focused = focused_window.entity();
        let origin_space = spaces
            .iter()
            .filter(|(_, id, _)| id.is_some_and(|id| id.0 == *space_id))
            .find(|(space, _, _)| {
                focused.is_some_and(|focused| window_hierarchy.get(*space) == Some(focused))
            })
            .or_else(|| {
                spaces
                    .iter()
                    .find(|(_, id, _)| id.is_some_and(|id| id.0 == *space_id))
            })
            .map(|(space, _, _)| space);
        let Some(space) = origin_space
            .or_else(|| {
                spaces
                    .iter()
                    .find_map(|(space, _, is_current)| is_current.then_some(space))
            })
            .or_else(|| spaces.iter().next().map(|(space, _, _)| space))
        else {
            continue;
        };
        let bound_window = window_hierarchy.get(space);
        let Some(window) = bound_window
            .or(focused)
            .or_else(|| primary_window.single().ok())
        else {
            continue;
        };
        let target = RestoreIntent {
            root: *root,
            space,
            origin_matches: origin_space == Some(space),
            window,
            window_bound: bound_window.is_some(),
        };
        let operation = commands
            .spawn((
                Name::new("Restore archived layout"),
                vmux_ecs::OperationBundle::named("archive.restore"),
                vmux_ecs::OperationRetained,
            ))
            .id();
        commands.trigger(RestoreRequest {
            operation,
            root: target.root,
            space: target.space,
            window: target.window,
            origin_matches: target.origin_matches,
            window_bound: target.window_bound,
        });
    }
}
