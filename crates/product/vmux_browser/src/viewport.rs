use bevy::ecs::system::SystemParam;
use bevy::prelude::{
    Add, App, ChildOf, Commands, Component, Entity, EntityEvent, Has, IntoScheduleConfigs, Message,
    MessageReader, MessageWriter, Name, NonSend, On, Plugin, PostUpdate, Query, Remove, Res,
    SystemSet, Vec2, Window, With, Without,
};
use bevy::window::WindowResized;
use bevy::winit::{EventLoopProxyWrapper, WinitUserEvent};
use bevy_cef::prelude::{Browsers, HostWindow, WebviewSize};
use vmux_ecs::overlay::WindowOverlay;
use vmux_layout::Browser;
use vmux_layout::window::FocusedWindow;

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
    applied: Option<(Vec2, f32, Option<Entity>)>,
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

struct ResizeOps<'a>(&'a Resize);

impl ResizeOps<'_> {
    fn matches(&self, previous: (Vec2, f32, Option<Entity>)) -> bool {
        self.0.size == previous.0
            && (self.0.scale - previous.1).abs() < 0.01
            && self.0.window == previous.2
    }

    fn snapshot(&self) -> (Vec2, f32, Option<Entity>) {
        (self.0.size, self.0.scale, self.0.window)
    }
}

#[derive(SystemParam)]
struct Windows<'w, 's> {
    hosts: Query<'w, 's, &'static HostWindow>,
    windows: Query<'w, 's, &'static Window>,
    focused: FocusedWindow<'w, 's>,
}

impl Windows<'_, '_> {
    fn target(&self, owner: Entity, size: Vec2) -> Resize {
        let window = self
            .hosts
            .get(owner)
            .ok()
            .map(|host| host.0)
            .or(self.focused.entity());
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
    owners: Query<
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
    mut owners: Query<(Entity, &mut Available), (With<Browser>, Without<WindowOverlay>)>,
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
            .is_some_and(|previous| ResizeOps(&target).matches(previous))
        {
            continue;
        }
        if let Some(attempt) = receipt.pending {
            if attempts
                .get(attempt)
                .is_ok_and(|previous| ResizeOps(&target).matches(ResizeOps(previous).snapshot()))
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
    browsers: Option<NonSend<Browsers>>,
    mut requests: MessageReader<ResizeRequested>,
    attempts: Query<(&Resize, &ChildOf, Has<vmux_ecs::Active>)>,
    mut completed: MessageWriter<ResizeCompleted>,
) {
    let Some(browsers) = browsers else {
        return;
    };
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
    mut completed: MessageReader<ResizeCompleted>,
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
            && ResizeOps(&windows.target(owner, size.0)).matches(ResizeOps(target).snapshot())
        {
            receipt.applied = Some(ResizeOps(target).snapshot());
        }
    }
    if submitted_any {
        wakes.write(WakeRequested);
    }
}

fn wake(mut requests: MessageReader<WakeRequested>, proxy: Option<Res<EventLoopProxyWrapper>>) {
    if requests.read().count() == 0 {
        return;
    }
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
