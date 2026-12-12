use bevy::ecs::system::{NonSendMarker, SystemParam};
use bevy::prelude::{
    App, ChildOf, Commands, Component, Entity, EntityEvent, Has, IntoScheduleConfigs, Message,
    MessageReader, MessageWriter, Name, NonSend, On, Plugin, PostUpdate, Query, Remove, SystemSet,
    Vec2, Window, With, Without,
};
#[cfg(target_os = "macos")]
use bevy::winit::WINIT_WINDOWS;
use bevy_cef::prelude::{BinIpcSurfaceGeneration, Browsers, HostWindow, WebviewWindowed};
#[cfg(target_os = "macos")]
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use vmux_layout::LayoutCef;
use vmux_layout::window::FocusedWindow;

pub(crate) struct LayoutPlacementPlugin;

impl Plugin for LayoutPlacementPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<PlacementRequested>()
            .add_message::<WindowMatched>()
            .add_message::<FrameRequested>()
            .add_message::<PlacementCompleted>()
            .add_message::<RaiseRequested>()
            .add_message::<RaiseCompleted>()
            .add_systems(
                PostUpdate,
                (
                    initialize,
                    select,
                    match_window,
                    place,
                    apply,
                    confirm,
                    raise,
                    finish,
                )
                    .chain()
                    .in_set(PlacementSet)
                    .after(crate::present::LayoutChildrenSet)
                    .before(crate::BrowserSystemSet::SyncWindowedFrames),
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
    raised: Option<(Entity, Vec2, f32, u64)>,
    pending: Option<Entity>,
}

#[derive(Component, Clone, Copy)]
struct Placement {
    window: Entity,
    size: Vec2,
    scale: f32,
    generation: u64,
}

struct PlacementOps<'a>(&'a Placement);

impl PlacementOps<'_> {
    fn geometry(&self) -> (Entity, Vec2, f32, u64) {
        (self.0.window, self.0.size, self.0.scale, self.0.generation)
    }

    fn matches(&self, previous: (Entity, Vec2, f32, u64)) -> bool {
        self.geometry() == previous
    }
}

#[derive(SystemParam)]
struct Windows<'w, 's> {
    hosts: Query<'w, 's, &'static HostWindow>,
    generations: Query<'w, 's, &'static BinIpcSurfaceGeneration>,
    windows: Query<'w, 's, &'static Window>,
    focused: FocusedWindow<'w, 's>,
}

impl Windows<'_, '_> {
    fn target(&self, owner: Entity) -> Option<Placement> {
        let window = self
            .hosts
            .get(owner)
            .ok()
            .map(|host| host.0)
            .or(self.focused.entity())?;
        let native = self.windows.get(window).ok()?;
        let size = Vec2::new(
            native.resolution.physical_width() as f32,
            native.resolution.physical_height() as f32,
        );
        let scale = native.resolution.scale_factor();
        if size.x <= 0.0 || size.y <= 0.0 || !scale.is_finite() || scale <= 0.0 {
            return None;
        }
        Some(Placement {
            window,
            size,
            scale,
            generation: self
                .generations
                .get(owner)
                .map_or(0, |generation| generation.0),
        })
    }
}

#[derive(SystemParam)]
struct NativeWindows {
    _thread: NonSendMarker,
}

impl NativeWindows {
    #[cfg(target_os = "macos")]
    fn matches(&self, browsers: &Browsers, owner: Entity, host: Entity) -> bool {
        WINIT_WINDOWS.with_borrow(|windows| {
            let Some(window) = windows.get_window(host) else {
                return false;
            };
            let Ok(handle) = window.window_handle() else {
                return false;
            };
            let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
                return false;
            };
            let view: &objc2_app_kit::NSView = unsafe { &*handle.ns_view.as_ptr().cast() };
            let Some(window) = view.window() else {
                return false;
            };
            let identity = (&*window as *const objc2_app_kit::NSWindow) as isize;
            browsers.windowed_view_matches_window(&owner, identity)
        })
    }

    #[cfg(not(target_os = "macos"))]
    fn matches(&self, browsers: &Browsers, owner: Entity, _: Entity) -> bool {
        browsers.has_browser(owner) && browsers.is_windowed(&owner) == Some(true)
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
    owners: Query<Entity, (With<LayoutCef>, With<WebviewWindowed>, Without<History>)>,
    mut commands: Commands,
) {
    for owner in &owners {
        commands.entity(owner).insert(History::default());
    }
}

fn select(
    mut owners: Query<(Entity, &mut History), (With<LayoutCef>, With<WebviewWindowed>)>,
    windows: Windows,
    mut requested: MessageWriter<PlacementRequested>,
    mut commands: Commands,
) {
    for (owner, mut history) in &mut owners {
        if let Some(attempt) = history.pending.take() {
            commands.entity(attempt).try_despawn();
        }
        let Some(target) = windows.target(owner) else {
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
    browsers: Option<NonSend<Browsers>>,
    native: NativeWindows,
    mut requested: MessageReader<PlacementRequested>,
    attempts: Query<(&Placement, &ChildOf, Has<vmux_ecs::Active>)>,
    mut matched: MessageWriter<WindowMatched>,
) {
    let Some(browsers) = browsers else {
        return;
    };
    for request in requested.read() {
        let Ok((target, parent, active)) = attempts.get(request.0) else {
            continue;
        };
        matched.write(WindowMatched {
            attempt: request.0,
            matched: active && native.matches(&browsers, parent.parent(), target.window),
        });
    }
}

fn place(
    mut matched: MessageReader<WindowMatched>,
    attempts: Query<(&Placement, &ChildOf)>,
    mut owners: Query<&mut History, (With<LayoutCef>, With<WebviewWindowed>)>,
    windows: Windows,
    mut requested: MessageWriter<FrameRequested>,
    mut commands: Commands,
) {
    for event in matched.read() {
        let Ok((target, parent)) = attempts.get(event.attempt) else {
            continue;
        };
        let owner = parent.parent();
        let Ok(mut history) = owners.get_mut(owner) else {
            commands.entity(event.attempt).try_despawn();
            continue;
        };
        if history.pending != Some(event.attempt) {
            commands.entity(event.attempt).try_despawn();
            continue;
        }
        if !event.matched
            || windows.target(owner).is_none_or(|current| {
                !PlacementOps(&current).matches(PlacementOps(target).geometry())
            })
        {
            history.pending = None;
            history.raised = None;
            commands.entity(event.attempt).try_despawn();
            continue;
        }
        requested.write(FrameRequested(event.attempt));
    }
}

fn apply(
    browsers: Option<NonSend<Browsers>>,
    native: NativeWindows,
    windows: Windows,
    mut requested: MessageReader<FrameRequested>,
    attempts: Query<(&Placement, &ChildOf, Has<vmux_ecs::Active>)>,
    mut completed: MessageWriter<PlacementCompleted>,
) {
    let Some(browsers) = browsers else {
        return;
    };
    for request in requested.read() {
        let Ok((target, parent, active)) = attempts.get(request.0) else {
            continue;
        };
        let owner = parent.parent();
        let current = windows.target(owner);
        let valid = active
            && current.is_some_and(|current| {
                PlacementOps(&current).matches(PlacementOps(target).geometry())
            });
        let bound = valid && native.matches(&browsers, owner, target.window);
        if bound {
            browsers.set_windowed_hidden(&owner, false);
            browsers.set_windowed_frame(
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
                && native.matches(&browsers, owner, target.window)
                && browsers.windowed_view_ready(&owner),
        });
    }
}

fn confirm(
    mut completed: MessageReader<PlacementCompleted>,
    attempts: Query<(&Placement, &ChildOf)>,
    mut owners: Query<&mut History, (With<LayoutCef>, With<WebviewWindowed>)>,
    windows: Windows,
    mut requested: MessageWriter<RaiseRequested>,
    mut commands: Commands,
) {
    for event in completed.read() {
        let Ok((target, parent)) = attempts.get(event.attempt) else {
            continue;
        };
        let owner = parent.parent();
        let Ok(mut history) = owners.get_mut(owner) else {
            commands.entity(event.attempt).try_despawn();
            continue;
        };
        if history.pending != Some(event.attempt) {
            commands.entity(event.attempt).try_despawn();
            continue;
        }
        let current = windows.target(owner);
        if current
            .is_none_or(|current| !PlacementOps(&current).matches(PlacementOps(target).geometry()))
        {
            history.pending = None;
            commands.entity(event.attempt).try_despawn();
            continue;
        }
        if !event.ready
            || history
                .raised
                .is_some_and(|previous| PlacementOps(target).matches(previous))
        {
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
    browsers: Option<NonSend<Browsers>>,
    native: NativeWindows,
    windows: Windows,
    mut requested: MessageReader<RaiseRequested>,
    attempts: Query<(&Placement, &ChildOf, Has<vmux_ecs::Active>)>,
    mut completed: MessageWriter<RaiseCompleted>,
) {
    let Some(browsers) = browsers else {
        return;
    };
    for request in requested.read() {
        let Ok((target, parent, active)) = attempts.get(request.0) else {
            continue;
        };
        let current = windows.target(parent.parent());
        let valid = active
            && current.is_some_and(|current| {
                PlacementOps(&current).matches(PlacementOps(target).geometry())
            });
        completed.write(RaiseCompleted {
            attempt: request.0,
            raised: valid
                && native.matches(&browsers, parent.parent(), target.window)
                && browsers.try_raise_windowed_to_front(&parent.parent())
                && native.matches(&browsers, parent.parent(), target.window),
        });
    }
}

fn finish(
    mut completed: MessageReader<RaiseCompleted>,
    attempts: Query<(&Placement, &ChildOf)>,
    mut owners: Query<&mut History, (With<LayoutCef>, With<WebviewWindowed>)>,
    windows: Windows,
    mut commands: Commands,
) {
    for event in completed.read() {
        let Ok((target, parent)) = attempts.get(event.attempt) else {
            continue;
        };
        commands.entity(event.attempt).try_despawn();
        let owner = parent.parent();
        let Ok(mut history) = owners.get_mut(owner) else {
            continue;
        };
        if history.pending != Some(event.attempt) {
            continue;
        }
        history.pending = None;
        if event.raised
            && windows.target(owner).is_some_and(|current| {
                PlacementOps(&current).matches(PlacementOps(target).geometry())
            })
        {
            history.raised = Some(PlacementOps(target).geometry());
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
        let raised_here = history.raised.is_some_and(|previous| previous.0 == window);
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
