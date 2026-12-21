use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::prelude::{
    App, ChildOf, Commands, Entity, MessageReader, On, Or, Plugin, Query, Remove, Window, With,
    Without,
};
use std::time::{Duration, Instant};
use vmux_ecs::{DomainSet, PipelinePlugin};
use vmux_input::{NativeWheelInput, WheelPhase, WheelPlugin};

use crate::NavigationOperation;
use crate::present::{PaneFrame, WindowedFrameRect};

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct NativeHistoryReceiveSet;

pub(crate) struct NativeHistoryPlugin;

impl Plugin for NativeHistoryPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<WheelPlugin>() {
            app.add_plugins(WheelPlugin);
        }
        app.add_plugins(PipelinePlugin)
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
            .add_observer(retire_surface)
            .add_observer(retire_window);
    }
}

#[derive(Component, Clone, Copy)]
struct HistoryRegion {
    window: Entity,
    frame: WindowedFrameRect,
    invalidated_at: Option<Instant>,
}

struct HistoryRegionOps<'a>(&'a HistoryRegion);

impl HistoryRegionOps<'_> {
    fn contains(&self, window: Entity, position: Vec2) -> bool {
        self.0.window == window && self.0.frame.contains_position(position)
    }
}

impl WindowedFrameRect {
    fn scaled(frame: &PaneFrame, scale: f32) -> Option<Self> {
        let frame = Self {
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
            return None;
        }
        Some(frame)
    }

    fn contains_position(self, position: Vec2) -> bool {
        position.is_finite()
            && position.x >= self.left
            && position.x < self.right()
            && position.y >= self.top
            && position.y < self.bottom()
    }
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

impl Gesture {
    fn record(&mut self, input: &NativeWheelInput) -> bool {
        if self.ended || !self.frame.contains_position(input.position) || !input.delta.is_finite() {
            return false;
        }
        self.last_input = input.at;
        if input.delta == Vec2::ZERO {
            return true;
        }
        if self.delta.x != 0.0
            && input.delta.x != 0.0
            && self.delta.x.signum() != input.delta.x.signum()
        {
            self.delta = Vec2::ZERO;
            self.eligible_at = None;
        }
        self.delta.x += input.delta.x;
        self.delta.y += input.delta.y.abs();
        if self.delta.x.abs() >= 200.0 && self.eligible_at.is_none() {
            self.eligible_at = Some(input.at);
        }
        self.delta.is_finite()
            && (self.delta.x.abs() + self.delta.y < 12.0
                || self.delta.y <= self.delta.x.abs() * 0.65)
    }

    fn matches(
        &self,
        surface: Entity,
        operation: NavigationOperation,
        at: Instant,
        processed_at: Instant,
    ) -> bool {
        if self.claimed
            || self.surface != surface
            || self.eligible_at.is_none_or(|eligible| at < eligible)
            || at.saturating_duration_since(self.last_input) > Duration::from_millis(300)
            || processed_at.saturating_duration_since(self.last_input) > Duration::from_millis(300)
            || self.delta.x.abs() < 200.0
        {
            return false;
        }
        match operation {
            NavigationOperation::Back => self.delta.x < 0.0,
            NavigationOperation::Forward => self.delta.x > 0.0,
            _ => false,
        }
    }
}

#[derive(SystemParam)]
pub(crate) struct HistoryClaims<'w, 's> {
    regions:
        Query<'w, 's, (&'static mut HistoryRegion, &'static PaneFrame), With<vmux_layout::Browser>>,
    gestures: Query<'w, 's, (&'static Window, &'static mut HistoryGesture)>,
    hierarchy: vmux_layout::window::WindowHierarchy<'w, 's>,
    parents: Query<'w, 's, &'static ChildOf>,
    surfaces: vmux_layout::hosted_page::StackSurface<'w, 's>,
    blocked: Query<
        'w,
        's,
        (),
        Or<(
            With<bevy_cef::prelude::BinIpcBlocked>,
            With<vmux_layout::hosted_page::SurfaceBlocked>,
        )>,
    >,
}

impl HistoryClaims<'_, '_> {
    pub(crate) fn invalidate(&mut self, surface: Entity, at: Instant) {
        if let Ok((mut region, _)) = self.regions.get_mut(surface) {
            region.invalidated_at = Some(
                region
                    .invalidated_at
                    .map_or(at, |previous| previous.max(at)),
            );
        }
        for (_, mut state) in &mut self.gestures {
            if state
                .gesture
                .as_ref()
                .is_some_and(|gesture| gesture.surface == surface && gesture.started_at <= at)
            {
                state.gesture = None;
            }
        }
    }

    pub(crate) fn claim(
        &mut self,
        surface: Entity,
        operation: NavigationOperation,
        at: Instant,
    ) -> bool {
        let Ok((region, frame)) = self.regions.get(surface) else {
            return false;
        };
        let Ok(parent) = self.parents.get(surface) else {
            return false;
        };
        if self.blocked.contains(surface)
            || !self.surfaces.is_current(parent.parent(), surface)
            || self.hierarchy.get(surface) != Some(region.window)
        {
            return false;
        }
        let Ok((window, mut state)) = self.gestures.get_mut(region.window) else {
            return false;
        };
        let Some(gesture) = state.gesture.as_mut() else {
            return false;
        };
        if gesture.frame != region.frame
            || WindowedFrameRect::scaled(frame, window.resolution.scale_factor())
                != Some(region.frame)
            || region
                .invalidated_at
                .is_some_and(|invalidated| gesture.started_at <= invalidated)
            || !gesture.matches(surface, operation, at, Instant::now())
        {
            return false;
        }
        gesture.claimed = true;
        true
    }
}

fn initialize(
    windows: Query<Entity, (With<Window>, Without<HistoryGesture>)>,
    mut commands: Commands,
) {
    for window in &windows {
        commands.entity(window).insert(HistoryGesture::default());
    }
}

fn validate(
    regions: Query<&HistoryRegion, With<vmux_layout::Browser>>,
    mut gestures: Query<(Entity, &mut HistoryGesture)>,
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
    mut inputs: MessageReader<NativeWheelInput>,
    regions: Query<(Entity, &HistoryRegion), With<vmux_layout::Browser>>,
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
                    if !HistoryRegionOps(region).contains(window, input.position) {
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
                    if !gesture.frame.contains_position(input.position) {
                        state.gesture = None;
                        continue;
                    }
                    gesture.ended = true;
                }
                continue;
            }
        }
        if let Some(gesture) = state.gesture.as_mut()
            && !gesture.record(input)
        {
            state.gesture = None;
        }
    }
}

fn publish(
    pages: Query<(Entity, &PaneFrame), With<vmux_layout::Browser>>,
    windows: Query<&Window>,
    hierarchy: vmux_layout::window::WindowHierarchy,
    parents: Query<&ChildOf>,
    surfaces: vmux_layout::hosted_page::StackSurface,
    blocked: Query<
        (),
        Or<(
            With<bevy_cef::prelude::BinIpcBlocked>,
            With<vmux_layout::hosted_page::SurfaceBlocked>,
        )>,
    >,
    mut regions: Query<(Entity, &mut HistoryRegion)>,
    mut commands: Commands,
) {
    let mut accepted = Vec::new();
    for (surface, frame) in &pages {
        if accepted.len() == 64 || blocked.contains(surface) {
            continue;
        }
        let Ok(parent) = parents.get(surface) else {
            continue;
        };
        if !surfaces.is_current(parent.parent(), surface) {
            continue;
        }
        let Some(window) = hierarchy.get(surface) else {
            continue;
        };
        let Ok(owner) = windows.get(window) else {
            continue;
        };
        let Some(frame) = WindowedFrameRect::scaled(frame, owner.resolution.scale_factor()) else {
            continue;
        };
        accepted.push(surface);
        match regions.get_mut(surface) {
            Ok((_, mut region)) => {
                if region.window != window || region.frame != frame {
                    region.window = window;
                    region.frame = frame;
                    region.invalidated_at = Some(Instant::now());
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
    removed: On<Remove<vmux_layout::Browser>>,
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

fn retire_window(removed: On<Remove<Window>>, mut commands: Commands) {
    commands
        .entity(removed.event_target())
        .try_remove::<HistoryGesture>();
}

#[cfg(test)]
mod tests;
