use bevy_app::prelude::{App, Plugin, PostUpdate};
use bevy_ecs::prelude::{
    Add, ChildOf, Commands, Component, Entity, EntityEvent, Has, If, IntoScheduleConfigs, Message,
    MessageReader, MessageWriter, Name, NonSend, On, Populated, PopulatedMessageReader, Query,
    Remove, Res, SystemSet, With, Without,
};
use bevy_ecs::system::SystemParam;
use bevy_math::prelude::Vec2;
use bevy_window::WindowResized;
use bevy_window::prelude::Window;
use bevy_winit::{EventLoopProxyWrapper, WinitUserEvent};
use vmux_cef::prelude::{Browsers, WebviewSize};
use vmux_contract::layout::surface::Browser;
use vmux_contract::layout::window::{FocusedWindow, WindowHierarchy};
use vmux_contract::overlay::WindowOverlay;

pub(crate) struct ViewportPlugin;

impl Plugin for ViewportPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<WindowResized>()
            .add_message::<ResizeRequested>()
            .add_message::<ResizeCompleted>()
            .add_message::<WakeRequested>()
            .add_systems(
                PostUpdate,
                (initialize, observe, request, apply, confirm, wake)
                    .chain()
                    .in_set(ViewportSet)
                    .after(crate::present::RepaintSet),
            )
            .add_observer(retire::<Browser>)
            .add_observer(retire::<WebviewSize>)
            .add_observer(retire_overlay);
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct ViewportSet;

#[derive(Component, Default)]
struct Receipt {
    applied: Option<Resize>,
    pending: Option<Entity>,
    waiting: bool,
}

#[derive(Component, Default)]
struct Available(bool);

#[derive(Component, Clone, Copy)]
struct Resize {
    size: Vec2,
    scale: f32,
    window: Option<Entity>,
}

#[derive(SystemParam)]
struct Windows<'w, 's> {
    hierarchy: WindowHierarchy<'w, 's>,
    windows: Query<'w, 's, &'static Window>,
    focused: FocusedWindow<'w, 's>,
}

impl Windows<'_, '_> {
    fn matches(current: Resize, previous: Resize) -> bool {
        current.size == previous.size
            && (current.scale - previous.scale).abs() < 0.01
            && current.window == previous.window
    }

    fn target(&self, owner: Entity, size: Vec2) -> Resize {
        let window = self.hierarchy.get(owner).or(self.focused.entity());
        let scale = window
            .and_then(|entity| self.windows.get(entity).ok())
            .map(|window| window.resolution.scale_factor())
            .filter(|scale| scale.is_finite() && *scale > 0.0)
            .unwrap_or(1.0);
        Resize {
            size,
            scale,
            window,
        }
    }
}

#[derive(Message)]
struct ResizeRequested(Entity);

#[derive(Message)]
struct ResizeCompleted {
    attempt: Entity,
    submitted: bool,
}

#[derive(Message)]
struct WakeRequested;

fn initialize(
    owners: Populated<
        Entity,
        (
            With<Browser>,
            With<WebviewSize>,
            Without<WindowOverlay>,
            Without<Receipt>,
        ),
    >,
    mut commands: Commands,
) {
    for owner in &owners {
        commands
            .entity(owner)
            .insert((Receipt::default(), Available::default()));
    }
}

fn observe(
    browsers: Option<NonSend<Browsers>>,
    mut owners: Populated<(Entity, &mut Available), (With<Browser>, Without<WindowOverlay>)>,
) {
    for (owner, mut available) in &mut owners {
        let present = match &browsers {
            Some(browsers) => browsers.has_browser(owner),
            None => false,
        };
        if available.0 != present {
            available.0 = present;
        }
    }
}

fn request(
    mut owners: Query<
        (Entity, &WebviewSize, &Available, &mut Receipt),
        (With<Browser>, Without<WindowOverlay>),
    >,
    attempts: Query<&Resize>,
    windows: Windows,
    mut resized: MessageReader<WindowResized>,
    mut requests: MessageWriter<ResizeRequested>,
    mut wakes: MessageWriter<WakeRequested>,
    mut commands: Commands,
) {
    let force = resized.read().count() > 0;
    let mut newly_waiting = false;
    for (owner, size, available, mut receipt) in &mut owners {
        if force {
            receipt.applied = None;
            if let Some(attempt) = receipt.pending {
                receipt.pending = None;
                commands.entity(attempt).try_despawn();
            }
        }
        if !available.0 {
            newly_waiting |= !receipt.waiting;
            if !receipt.waiting {
                receipt.waiting = true;
            }
            if receipt.applied.is_some() {
                receipt.applied = None;
            }
            if let Some(attempt) = receipt.pending {
                receipt.pending = None;
                commands.entity(attempt).try_despawn();
            }
            continue;
        }
        if receipt.waiting {
            receipt.waiting = false;
        }
        let target = windows.target(owner, size.0);
        if receipt
            .applied
            .is_some_and(|previous| Windows::matches(target, previous))
        {
            continue;
        }
        if let Some(attempt) = receipt.pending {
            if attempts
                .get(attempt)
                .is_ok_and(|previous| Windows::matches(target, *previous))
            {
                continue;
            }
            receipt.pending = None;
            commands.entity(attempt).try_despawn();
        }
        let attempt = commands
            .spawn((
                Name::new("Viewport resize"),
                target,
                vmux_ecs::Active,
                ChildOf(owner),
            ))
            .id();
        receipt.pending = Some(attempt);
        requests.write(ResizeRequested(attempt));
    }
    if newly_waiting {
        wakes.write(WakeRequested);
    }
}

fn apply(
    If(browsers): If<NonSend<Browsers>>,
    mut requests: PopulatedMessageReader<ResizeRequested>,
    attempts: Query<(&Resize, &ChildOf, Has<vmux_ecs::Active>)>,
    mut completed: MessageWriter<ResizeCompleted>,
) {
    for request in requests.read() {
        let Ok((target, parent, active)) = attempts.get(request.0) else {
            continue;
        };
        let owner = parent.parent();
        let submitted = active && browsers.has_browser(owner);
        if submitted {
            browsers.resize(&owner, target.size, target.scale);
        }
        completed.write(ResizeCompleted {
            attempt: request.0,
            submitted,
        });
    }
}

fn confirm(
    mut completed: PopulatedMessageReader<ResizeCompleted>,
    attempts: Query<(&Resize, &ChildOf)>,
    mut owners: Query<
        (&WebviewSize, &Available, &mut Receipt),
        (With<Browser>, Without<WindowOverlay>),
    >,
    windows: Windows,
    mut wakes: MessageWriter<WakeRequested>,
    mut commands: Commands,
) {
    let mut submitted_any = false;
    for event in completed.read() {
        let Ok((target, parent)) = attempts.get(event.attempt) else {
            continue;
        };
        submitted_any |= event.submitted;
        commands.entity(event.attempt).try_despawn();
        let owner = parent.parent();
        let Ok((size, available, mut receipt)) = owners.get_mut(owner) else {
            continue;
        };
        if receipt.pending != Some(event.attempt) {
            continue;
        }
        receipt.pending = None;
        if event.submitted
            && available.0
            && Windows::matches(windows.target(owner, size.0), *target)
        {
            receipt.applied = Some(*target);
        }
    }
    if submitted_any {
        wakes.write(WakeRequested);
    }
}

fn wake(
    mut requests: PopulatedMessageReader<WakeRequested>,
    proxy: Option<Res<EventLoopProxyWrapper>>,
) {
    requests.clear();
    if let Some(proxy) = proxy {
        let _ = proxy.send_event(WinitUserEvent::WakeUp);
    }
}

fn retire<T: Component>(
    removed: On<Remove<T>>,
    mut owners: Query<&mut Receipt>,
    mut commands: Commands,
) {
    let owner = removed.event_target();
    if let Ok(mut receipt) = owners.get_mut(owner)
        && let Some(attempt) = receipt.pending
    {
        receipt.pending = None;
        commands.entity(attempt).try_despawn();
    }
    commands.entity(owner).try_remove::<(Receipt, Available)>();
}

fn retire_overlay(
    added: On<Add<WindowOverlay>>,
    mut owners: Query<&mut Receipt>,
    mut commands: Commands,
) {
    let owner = added.event_target();
    if let Ok(mut receipt) = owners.get_mut(owner)
        && let Some(attempt) = receipt.pending
    {
        receipt.pending = None;
        commands.entity(attempt).try_despawn();
    }
    commands.entity(owner).try_remove::<(Receipt, Available)>();
}

#[cfg(test)]
mod tests;
