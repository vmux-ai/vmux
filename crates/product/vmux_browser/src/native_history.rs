use std::time::{Duration, Instant};
use vmux_cef::prelude::BinIpcBlocked;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_math::prelude::*;
use bevy_window::prelude::*;
use vmux_contract::layout::surface::{Browser, StackSurface, SurfaceBlocked};
use vmux_contract::layout::window::WindowHierarchy;
use vmux_ecs::input::{NativeWheelInput, WheelPhase};
use vmux_ecs::time::Clock;
use vmux_ecs::{CascadeRemovePlugin, DomainSet, PipelinePlugin};

use crate::present::{PaneFrame, WindowedFrameRect};
use crate::{NavigationOperation, NavigationRequest};

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct NativeHistoryReceiveSet;

#[derive(Event)]
pub(crate) struct HistoryInvalidate {
    pub(crate) surface: Entity,
    pub(crate) at: Instant,
}

#[derive(Event)]
pub(crate) struct HistoryClaimRequest {
    pub(crate) surface: Entity,
    pub(crate) operation: NavigationOperation,
    pub(crate) at: Instant,
}

pub(crate) struct NativeHistoryPlugin;

impl Plugin for NativeHistoryPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            PipelinePlugin,
            CascadeRemovePlugin::<Window, HistoryGesture>::default(),
        ))
        .init_resource::<Clock>()
        .add_message::<NativeWheelInput>()
        .add_message::<NavigationRequest>()
        .add_systems(
            Update,
            (initialize, validate, receive)
                .chain()
                .in_set(NativeHistoryReceiveSet)
                .in_set(DomainSet::Command),
        )
        .add_systems(
            PostUpdate,
            publish
                .after(crate::BrowserSystemSet::SyncWindowedFrames)
                .after(crate::present::NativeSyncSet::WindowedFrames),
        )
        .add_observer(on_invalidate)
        .add_observer(on_claim)
        .add_observer(retire_surface);
    }
}

#[derive(Component, Clone, Copy)]
struct HistoryRegion {
    window: Entity,
    frame: WindowedFrameRect,
    invalidated_at: Option<Instant>,
}

#[derive(Component, Default)]
struct HistoryGesture {
    input_at: Option<Instant>,
    gesture: Option<Gesture>,
}

struct Gesture {
    surface: Entity,
    frame: WindowedFrameRect,
    delta: Vec2,
    started_at: Instant,
    last_input: Instant,
    eligible_at: Option<Instant>,
    claimed: bool,
    ended: bool,
}

impl TryFrom<(Gesture, &NativeWheelInput)> for Gesture {
    type Error = ();

    fn try_from((mut gesture, input): (Gesture, &NativeWheelInput)) -> Result<Self, Self::Error> {
        let in_frame = input.position.is_finite()
            && input.position.x >= gesture.frame.left
            && input.position.x < gesture.frame.left + gesture.frame.width
            && input.position.y >= gesture.frame.top
            && input.position.y < gesture.frame.top + gesture.frame.height;
        if gesture.ended || !in_frame || !input.delta.is_finite() {
            return Err(());
        }
        gesture.last_input = input.at;
        if input.delta == Vec2::ZERO {
            return Ok(gesture);
        }
        if gesture.delta.x != 0.0
            && input.delta.x != 0.0
            && gesture.delta.x.signum() != input.delta.x.signum()
        {
            gesture.delta = Vec2::ZERO;
            gesture.eligible_at = None;
        }
        gesture.delta.x += input.delta.x;
        gesture.delta.y += input.delta.y.abs();
        if gesture.delta.x.abs() >= 200.0 && gesture.eligible_at.is_none() {
            gesture.eligible_at = Some(input.at);
        }
        if gesture.delta.is_finite()
            && (gesture.delta.x.abs() + gesture.delta.y < 12.0
                || gesture.delta.y <= gesture.delta.x.abs() * 0.65)
        {
            Ok(gesture)
        } else {
            Err(())
        }
    }
}

fn on_invalidate(
    trigger: On<HistoryInvalidate>,
    mut regions: Query<&mut HistoryRegion, With<Browser>>,
    mut gestures: Query<&mut HistoryGesture>,
) {
    let surface = trigger.event().surface;
    let at = trigger.event().at;
    if let Ok(mut region) = regions.get_mut(surface) {
        region.invalidated_at = Some(
            region
                .invalidated_at
                .map_or(at, |previous| previous.max(at)),
        );
    }
    for mut state in &mut gestures {
        if state
            .gesture
            .as_ref()
            .is_some_and(|gesture| gesture.surface == surface && gesture.started_at <= at)
        {
            state.gesture = None;
        }
    }
}

fn on_claim(
    trigger: On<HistoryClaimRequest>,
    regions: Query<(&HistoryRegion, &PaneFrame, &ChildOf), With<Browser>>,
    mut gestures: Query<(&Window, &mut HistoryGesture)>,
    hierarchy: WindowHierarchy,
    surfaces: StackSurface,
    clock: Res<Clock>,
    blocked: Query<(), Or<(With<BinIpcBlocked>, With<SurfaceBlocked>)>>,
    mut navigations: MessageWriter<NavigationRequest>,
) {
    let event = trigger.event();
    let surface = event.surface;
    let Ok((region, frame, parent)) = regions.get(surface) else {
        return;
    };
    if blocked.contains(surface)
        || !surfaces.is_current(parent.parent(), surface)
        || hierarchy.get(surface) != Some(region.window)
    {
        return;
    }
    let Ok((window, mut state)) = gestures.get_mut(region.window) else {
        return;
    };
    let Some(gesture) = state.gesture.as_mut() else {
        return;
    };
    let scale = window.resolution.scale_factor();
    let scaled = WindowedFrameRect {
        left: frame.left * scale,
        top: frame.top * scale,
        width: frame.width * scale,
        height: frame.height * scale,
    };
    let valid_scaled = scale.is_finite()
        && scale > 0.0
        && scaled.left.is_finite()
        && scaled.top.is_finite()
        && scaled.width.is_finite()
        && scaled.height.is_finite()
        && scaled.width > 0.0
        && scaled.height > 0.0;
    let processed_at = Instant::from(&*clock);
    let direction_matches = match event.operation {
        NavigationOperation::Back => gesture.delta.x < 0.0,
        NavigationOperation::Forward => gesture.delta.x > 0.0,
        _ => false,
    };
    if gesture.frame != region.frame
        || !valid_scaled
        || scaled != region.frame
        || region
            .invalidated_at
            .is_some_and(|invalidated| gesture.started_at <= invalidated)
        || gesture.claimed
        || gesture.surface != surface
        || gesture
            .eligible_at
            .is_none_or(|eligible| event.at < eligible)
        || event.at.saturating_duration_since(gesture.last_input) > Duration::from_millis(300)
        || processed_at.saturating_duration_since(gesture.last_input) > Duration::from_millis(300)
        || gesture.delta.x.abs() < 200.0
        || !direction_matches
    {
        return;
    }
    gesture.claimed = true;
    navigations.write(NavigationRequest::from((surface, event.operation)));
}

fn initialize(
    windows: Populated<Entity, (With<Window>, Without<HistoryGesture>)>,
    mut commands: Commands,
) {
    for window in &windows {
        commands.entity(window).insert(HistoryGesture::default());
    }
}

fn validate(
    regions: Query<&HistoryRegion, With<Browser>>,
    mut gestures: Populated<(Entity, &mut HistoryGesture)>,
) {
    for (window, mut state) in &mut gestures {
        let Some(gesture) = state.gesture.as_ref() else {
            continue;
        };
        if !regions
            .get(gesture.surface)
            .is_ok_and(|region| region.window == window && region.frame == gesture.frame)
        {
            state.gesture = None;
        }
    }
}

fn receive(
    mut inputs: PopulatedMessageReader<NativeWheelInput>,
    regions: Query<(Entity, &HistoryRegion), With<Browser>>,
    mut gestures: Query<&mut HistoryGesture, With<Window>>,
) {
    for input in inputs.read() {
        let Some(window) = input.window else {
            if matches!(input.phase, WheelPhase::Cancel | WheelPhase::Unsupported) {
                for mut state in &mut gestures {
                    if state.input_at.is_none_or(|at| input.at >= at) {
                        state.gesture = None;
                        state.input_at = Some(input.at);
                    }
                }
            }
            continue;
        };
        let Ok(mut state) = gestures.get_mut(window) else {
            continue;
        };
        if state.input_at.is_some_and(|at| input.at < at) {
            continue;
        }
        state.input_at = Some(input.at);
        if !input.has_native_event
            || !input.precise
            || input.modifiers.ctrl
            || input.modifiers.shift
            || input.modifiers.alt
            || input.modifiers.super_key
        {
            state.gesture = None;
            continue;
        }
        match input.phase {
            WheelPhase::Cancel | WheelPhase::Unsupported => {
                state.gesture = None;
                continue;
            }
            WheelPhase::Momentum => continue,
            WheelPhase::Begin => {
                let mut target = None;
                let mut ambiguous = false;
                for (surface, region) in &regions {
                    let contains = input.position.is_finite()
                        && input.position.x >= region.frame.left
                        && input.position.x < region.frame.left + region.frame.width
                        && input.position.y >= region.frame.top
                        && input.position.y < region.frame.top + region.frame.height;
                    if region.window != window || !contains {
                        continue;
                    }
                    if target.is_some() {
                        ambiguous = true;
                        break;
                    }
                    target = Some((surface, region));
                }
                state.gesture = None;
                if ambiguous {
                    continue;
                }
                let Some((surface, region)) = target else {
                    continue;
                };
                if region.invalidated_at.is_some_and(|at| input.at <= at) {
                    continue;
                }
                state.gesture = Some(Gesture {
                    surface,
                    frame: region.frame,
                    delta: Vec2::ZERO,
                    started_at: input.at,
                    last_input: input.at,
                    eligible_at: None,
                    claimed: false,
                    ended: false,
                });
            }
            WheelPhase::Changed => {}
            WheelPhase::End => {
                if let Some(gesture) = state.gesture.as_mut() {
                    let contains = input.position.is_finite()
                        && input.position.x >= gesture.frame.left
                        && input.position.x < gesture.frame.left + gesture.frame.width
                        && input.position.y >= gesture.frame.top
                        && input.position.y < gesture.frame.top + gesture.frame.height;
                    if !contains {
                        state.gesture = None;
                        continue;
                    }
                    gesture.ended = true;
                }
                continue;
            }
        }
        if let Some(gesture) = state.gesture.take() {
            state.gesture = Gesture::try_from((gesture, input)).ok();
        }
    }
}

fn publish(
    pages: Query<
        (Entity, &PaneFrame, &ChildOf),
        (
            With<Browser>,
            Without<BinIpcBlocked>,
            Without<SurfaceBlocked>,
        ),
    >,
    windows: Query<&Window>,
    hierarchy: WindowHierarchy,
    surfaces: StackSurface,
    clock: Res<Clock>,
    mut regions: Query<(Entity, &mut HistoryRegion)>,
    mut commands: Commands,
) {
    let mut accepted = Vec::new();
    for (surface, frame, parent) in &pages {
        if accepted.len() == 64 {
            continue;
        }
        if !surfaces.is_current(parent.parent(), surface) {
            continue;
        }
        let Some(window) = hierarchy.get(surface) else {
            continue;
        };
        let Ok(owner) = windows.get(window) else {
            continue;
        };
        let scale = owner.resolution.scale_factor();
        let frame = WindowedFrameRect {
            left: frame.left * scale,
            top: frame.top * scale,
            width: frame.width * scale,
            height: frame.height * scale,
        };
        if !scale.is_finite()
            || scale <= 0.0
            || !frame.left.is_finite()
            || !frame.top.is_finite()
            || !frame.width.is_finite()
            || !frame.height.is_finite()
            || frame.width <= 0.0
            || frame.height <= 0.0
        {
            continue;
        }
        accepted.push(surface);
        match regions.get_mut(surface) {
            Ok((_, mut region)) => {
                if region.window != window || region.frame != frame {
                    region.window = window;
                    region.frame = frame;
                    region.invalidated_at = Some(Instant::from(&*clock));
                }
            }
            Err(_) => {
                commands.entity(surface).insert(HistoryRegion {
                    window,
                    frame,
                    invalidated_at: None,
                });
            }
        }
    }
    for (surface, _) in &regions {
        if !accepted.contains(&surface) {
            commands.entity(surface).remove::<HistoryRegion>();
        }
    }
}

fn retire_surface(
    removed: On<Remove<Browser>>,
    mut gestures: Query<&mut HistoryGesture>,
    mut commands: Commands,
) {
    let surface = removed.event_target();
    commands.entity(surface).try_remove::<HistoryRegion>();
    for mut state in &mut gestures {
        if state
            .gesture
            .as_ref()
            .is_some_and(|gesture| gesture.surface == surface)
        {
            state.gesture = None;
        }
    }
}

#[cfg(test)]
mod tests;
