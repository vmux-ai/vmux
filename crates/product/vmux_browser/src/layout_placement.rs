use bevy_app::prelude::{App, Plugin, PostUpdate};
use bevy_ecs::prelude::{
    ChildOf, Commands, Component, Entity, EntityEvent, Has, If, IntoScheduleConfigs, Message,
    MessageWriter, Name, NonSend, On, Populated, PopulatedMessageReader, Query, Remove, SystemSet,
    With, Without,
};
use bevy_math::prelude::Vec2;
use bevy_window::prelude::Window;
use vmux_cef::prelude::{
    BinIpcSurfaceGeneration, Browsers, HostWindow, WebviewWindowed, set_windowed_frame,
    set_windowed_hidden, try_raise_windowed_to_front, windowed_view_ready,
};
use vmux_contract::layout::surface::LayoutCef;
use vmux_contract::layout::window::FocusedWindow;

use crate::platform::WindowedViewWindowMatch;

pub(crate) struct LayoutPlacementPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum PlacementStep {
    Prepare,
    Apply,
}

impl Plugin for LayoutPlacementPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<PlacementRequested>()
            .add_message::<WindowMatched>()
            .add_message::<FrameRequested>()
            .add_message::<PlacementCompleted>()
            .add_message::<RaiseRequested>()
            .add_message::<RaiseCompleted>()
            .configure_sets(
                PostUpdate,
                (PlacementStep::Prepare, PlacementStep::Apply)
                    .chain()
                    .in_set(PlacementSet)
                    .after(crate::present::LayoutChildrenSet)
                    .before(crate::BrowserSystemSet::SyncWindowedFrames),
            )
            .add_systems(
                PostUpdate,
                (
                    (initialize, select, match_window, place)
                        .chain()
                        .in_set(PlacementStep::Prepare),
                    (apply, confirm, raise, finish)
                        .chain()
                        .in_set(PlacementStep::Apply),
                ),
            )
            .add_observer(retire::<LayoutCef>)
            .add_observer(retire::<WebviewWindowed>)
            .add_observer(retire_window);
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct PlacementSet;

#[derive(Component, Default)]
struct History {
    raised: Option<Placement>,
    pending: Option<Entity>,
}

#[derive(Component, Clone, Copy, PartialEq)]
struct Placement {
    window: Entity,
    size: Vec2,
    scale: f32,
    generation: u64,
}

impl TryFrom<(Entity, &Window, u64)> for Placement {
    type Error = ();

    fn try_from((window, native, generation): (Entity, &Window, u64)) -> Result<Self, Self::Error> {
        let size = Vec2::new(
            native.resolution.physical_width() as f32,
            native.resolution.physical_height() as f32,
        );
        let scale = native.resolution.scale_factor();
        if size.x <= 0.0 || size.y <= 0.0 || !scale.is_finite() || scale <= 0.0 {
            return Err(());
        }
        Ok(Self {
            window,
            size,
            scale,
            generation,
        })
    }
}

#[derive(Message)]
struct WindowMatched {
    attempt: Entity,
    matched: bool,
}

#[derive(Message)]
struct FrameRequested(Entity);

#[derive(Message)]
struct PlacementRequested(Entity);

#[derive(Message)]
struct PlacementCompleted {
    attempt: Entity,
    ready: bool,
}

#[derive(Message)]
struct RaiseRequested(Entity);

#[derive(Message)]
struct RaiseCompleted {
    attempt: Entity,
    raised: bool,
}

fn initialize(
    owners: Populated<Entity, (With<LayoutCef>, With<WebviewWindowed>, Without<History>)>,
    mut commands: Commands,
) {
    for owner in &owners {
        commands.entity(owner).insert(History::default());
    }
}

fn select(
    mut owners: Populated<
        (
            Entity,
            &mut History,
            Option<&HostWindow>,
            Option<&BinIpcSurfaceGeneration>,
        ),
        (With<LayoutCef>, With<WebviewWindowed>),
    >,
    windows: Query<&Window>,
    focused: FocusedWindow,
    mut requested: MessageWriter<PlacementRequested>,
    mut commands: Commands,
) {
    let focused_window = focused.entity();
    for (owner, mut history, host, generation) in &mut owners {
        if let Some(attempt) = history.pending.take() {
            commands.entity(attempt).try_despawn();
        }
        let target = host
            .map(|host| host.0)
            .or(focused_window)
            .and_then(|window| {
                let native = windows.get(window).ok()?;
                Placement::try_from((window, native, generation.map_or(0, |g| g.0))).ok()
            });
        let Some(target) = target else {
            if history.raised.is_some() {
                history.raised = None;
            }
            continue;
        };
        let attempt = commands
            .spawn((
                Name::new("Layout native placement"),
                target,
                vmux_ecs::Active,
                ChildOf(owner),
            ))
            .id();
        history.pending = Some(attempt);
        requested.write(PlacementRequested(attempt));
    }
}

fn match_window(
    If(browsers): If<NonSend<Browsers>>,
    mut requested: PopulatedMessageReader<PlacementRequested>,
    attempts: Query<(&Placement, &ChildOf, Has<vmux_ecs::Active>)>,
    mut matched: MessageWriter<WindowMatched>,
) {
    for request in requested.read() {
        let Ok((target, parent, active)) = attempts.get(request.0) else {
            continue;
        };
        matched.write(WindowMatched {
            attempt: request.0,
            matched: active
                && WindowedViewWindowMatch::from((&*browsers, parent.parent(), target.window)).0,
        });
    }
}

fn place(
    mut matched: PopulatedMessageReader<WindowMatched>,
    attempts: Query<(&Placement, &ChildOf)>,
    mut owners: Query<
        (
            &mut History,
            Option<&HostWindow>,
            Option<&BinIpcSurfaceGeneration>,
        ),
        (With<LayoutCef>, With<WebviewWindowed>),
    >,
    windows: Query<&Window>,
    focused: FocusedWindow,
    mut requested: MessageWriter<FrameRequested>,
    mut commands: Commands,
) {
    let focused_window = focused.entity();
    for event in matched.read() {
        let Ok((target, parent)) = attempts.get(event.attempt) else {
            continue;
        };
        let owner = parent.parent();
        let Ok((mut history, host, generation)) = owners.get_mut(owner) else {
            commands.entity(event.attempt).try_despawn();
            continue;
        };
        if history.pending != Some(event.attempt) {
            commands.entity(event.attempt).try_despawn();
            continue;
        }
        let current = host
            .map(|host| host.0)
            .or(focused_window)
            .and_then(|window| {
                let native = windows.get(window).ok()?;
                Placement::try_from((window, native, generation.map_or(0, |g| g.0))).ok()
            });
        if !event.matched || current.is_none_or(|current| current != *target) {
            history.pending = None;
            history.raised = None;
            commands.entity(event.attempt).try_despawn();
            continue;
        }
        requested.write(FrameRequested(event.attempt));
    }
}

fn apply(
    If(browsers): If<NonSend<Browsers>>,
    owners: Query<(Option<&HostWindow>, Option<&BinIpcSurfaceGeneration>)>,
    windows: Query<&Window>,
    focused: FocusedWindow,
    mut requested: PopulatedMessageReader<FrameRequested>,
    attempts: Query<(&Placement, &ChildOf, Has<vmux_ecs::Active>)>,
    mut completed: MessageWriter<PlacementCompleted>,
) {
    let focused_window = focused.entity();
    for request in requested.read() {
        let Ok((target, parent, active)) = attempts.get(request.0) else {
            continue;
        };
        let owner = parent.parent();
        let current = owners.get(owner).ok().and_then(|(host, generation)| {
            let window = host.map(|host| host.0).or(focused_window)?;
            let native = windows.get(window).ok()?;
            Placement::try_from((window, native, generation.map_or(0, |g| g.0))).ok()
        });
        let valid = active && current.is_some_and(|current| current == *target);
        let bound = valid && WindowedViewWindowMatch::from((&*browsers, owner, target.window)).0;
        if bound {
            set_windowed_hidden(&browsers, &owner, false);
            set_windowed_frame(
                &browsers,
                &owner,
                0.0,
                0.0,
                target.size.x,
                target.size.y,
                target.scale,
            );
        }
        completed.write(PlacementCompleted {
            attempt: request.0,
            ready: bound
                && WindowedViewWindowMatch::from((&*browsers, owner, target.window)).0
                && windowed_view_ready(&browsers, &owner),
        });
    }
}

fn confirm(
    mut completed: PopulatedMessageReader<PlacementCompleted>,
    attempts: Query<(&Placement, &ChildOf)>,
    mut owners: Query<
        (
            &mut History,
            Option<&HostWindow>,
            Option<&BinIpcSurfaceGeneration>,
        ),
        (With<LayoutCef>, With<WebviewWindowed>),
    >,
    windows: Query<&Window>,
    focused: FocusedWindow,
    mut requested: MessageWriter<RaiseRequested>,
    mut commands: Commands,
) {
    let focused_window = focused.entity();
    for event in completed.read() {
        let Ok((target, parent)) = attempts.get(event.attempt) else {
            continue;
        };
        let owner = parent.parent();
        let Ok((mut history, host, generation)) = owners.get_mut(owner) else {
            commands.entity(event.attempt).try_despawn();
            continue;
        };
        if history.pending != Some(event.attempt) {
            commands.entity(event.attempt).try_despawn();
            continue;
        }
        let current = host
            .map(|host| host.0)
            .or(focused_window)
            .and_then(|window| {
                let native = windows.get(window).ok()?;
                Placement::try_from((window, native, generation.map_or(0, |g| g.0))).ok()
            });
        if current.is_none_or(|current| current != *target) {
            history.pending = None;
            commands.entity(event.attempt).try_despawn();
            continue;
        }
        if !event.ready || history.raised.is_some_and(|previous| *target == previous) {
            if !event.ready {
                history.raised = None;
            }
            history.pending = None;
            commands.entity(event.attempt).try_despawn();
            continue;
        }
        requested.write(RaiseRequested(event.attempt));
    }
}

fn raise(
    If(browsers): If<NonSend<Browsers>>,
    owners: Query<(Option<&HostWindow>, Option<&BinIpcSurfaceGeneration>)>,
    windows: Query<&Window>,
    focused: FocusedWindow,
    mut requested: PopulatedMessageReader<RaiseRequested>,
    attempts: Query<(&Placement, &ChildOf, Has<vmux_ecs::Active>)>,
    mut completed: MessageWriter<RaiseCompleted>,
) {
    let focused_window = focused.entity();
    for request in requested.read() {
        let Ok((target, parent, active)) = attempts.get(request.0) else {
            continue;
        };
        let owner = parent.parent();
        let current = owners.get(owner).ok().and_then(|(host, generation)| {
            let window = host.map(|host| host.0).or(focused_window)?;
            let native = windows.get(window).ok()?;
            Placement::try_from((window, native, generation.map_or(0, |g| g.0))).ok()
        });
        let valid = active && current.is_some_and(|current| current == *target);
        completed.write(RaiseCompleted {
            attempt: request.0,
            raised: valid
                && WindowedViewWindowMatch::from((&*browsers, owner, target.window)).0
                && try_raise_windowed_to_front(&browsers, &owner)
                && WindowedViewWindowMatch::from((&*browsers, owner, target.window)).0,
        });
    }
}

fn finish(
    mut completed: PopulatedMessageReader<RaiseCompleted>,
    attempts: Query<(&Placement, &ChildOf)>,
    mut owners: Query<
        (
            &mut History,
            Option<&HostWindow>,
            Option<&BinIpcSurfaceGeneration>,
        ),
        (With<LayoutCef>, With<WebviewWindowed>),
    >,
    windows: Query<&Window>,
    focused: FocusedWindow,
    mut commands: Commands,
) {
    let focused_window = focused.entity();
    for event in completed.read() {
        let Ok((target, parent)) = attempts.get(event.attempt) else {
            continue;
        };
        commands.entity(event.attempt).try_despawn();
        let owner = parent.parent();
        let Ok((mut history, host, generation)) = owners.get_mut(owner) else {
            continue;
        };
        if history.pending != Some(event.attempt) {
            continue;
        }
        history.pending = None;
        let current = host
            .map(|host| host.0)
            .or(focused_window)
            .and_then(|window| {
                let native = windows.get(window).ok()?;
                Placement::try_from((window, native, generation.map_or(0, |g| g.0))).ok()
            });
        if event.raised && current.is_some_and(|current| current == *target) {
            history.raised = Some(*target);
        }
    }
}

fn retire<T: Component>(
    removed: On<Remove<T>>,
    mut owners: Query<&mut History>,
    mut commands: Commands,
) {
    let owner = removed.event_target();
    if let Ok(mut history) = owners.get_mut(owner)
        && let Some(attempt) = history.pending.take()
    {
        commands.entity(attempt).try_despawn();
    }
    commands.entity(owner).try_remove::<History>();
}

fn retire_window(
    removed: On<Remove<Window>>,
    mut owners: Query<&mut History>,
    attempts: Query<&Placement>,
    mut commands: Commands,
) {
    let window = removed.event_target();
    for mut history in &mut owners {
        let raised_here = history
            .raised
            .is_some_and(|previous| previous.window == window);
        let pending_here = history.pending.is_some_and(|attempt| {
            attempts
                .get(attempt)
                .is_ok_and(|target| target.window == window)
        });
        if !raised_here && !pending_here {
            continue;
        }
        history.raised = None;
        if let Some(attempt) = history.pending.take() {
            commands.entity(attempt).try_despawn();
        }
    }
}

#[cfg(test)]
mod tests;
