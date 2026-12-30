use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;

use super::{
    CloseOverlay, DismissOutsideOverlay, DismissTopOverlay, MoveOverlay, OpenOverlay, Overlay,
    OverlayBehavior, OverlayBounds, OverlayClosed, OverlayLayer, OverlayOpen, OverlayPlacement,
    OverlayPreviousFocus, OverlaySet, OverlaySize, ResizeOverlay,
};

pub(super) struct OverlayStatePlugin;

impl Plugin for OverlayStatePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<OverlayLayerCounter>()
            .configure_sets(
                Update,
                (ApplyPhase::Lifecycle, ApplyPhase::Geometry)
                    .chain()
                    .in_set(OverlaySet::Apply),
            )
            .add_systems(
                Update,
                (open, close, dismiss_top, dismiss_outside)
                    .chain()
                    .in_set(ApplyPhase::Lifecycle),
            )
            .add_systems(
                Update,
                (move_surface, resize_surface)
                    .chain()
                    .in_set(ApplyPhase::Geometry),
            );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ApplyPhase {
    Lifecycle,
    Geometry,
}

#[derive(Resource, Default)]
struct OverlayLayerCounter(u32);

fn open(
    mut requests: PopulatedMessageReader<OpenOverlay>,
    mut counter: ResMut<OverlayLayerCounter>,
    mut overlays: Query<(&mut OverlayOpen, Option<&mut OverlayLayer>), With<Overlay>>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let Ok((mut open, layer)) = overlays.get_mut(request.overlay) else {
            continue;
        };
        counter.0 = counter.0.saturating_add(1);
        let next_layer = counter.0;
        open.0 = true;
        if let Some(mut layer) = layer {
            layer.0 = next_layer;
        } else {
            commands
                .entity(request.overlay)
                .insert(OverlayLayer(next_layer));
        }
        if let Some(previous) = request.previous_focus {
            commands
                .entity(request.overlay)
                .insert(OverlayPreviousFocus(previous));
        }
    }
}

fn close(
    mut requests: PopulatedMessageReader<CloseOverlay>,
    mut overlays: Query<
        (
            &mut OverlayOpen,
            Option<&OverlayBehavior>,
            Option<&OverlayPreviousFocus>,
        ),
        With<Overlay>,
    >,
    mut closed: MessageWriter<OverlayClosed>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let Ok((mut open, behavior, previous)) = overlays.get_mut(request.overlay) else {
            continue;
        };
        if !open.0 {
            continue;
        }
        open.0 = false;
        let restore_focus = if behavior.copied().unwrap_or_default().restore_focus {
            previous.map(|item| item.0)
        } else {
            None
        };
        commands
            .entity(request.overlay)
            .remove::<OverlayPreviousFocus>();
        closed.write(OverlayClosed {
            overlay: request.overlay,
            restore_focus,
        });
    }
}

fn dismiss_top(
    mut requests: PopulatedMessageReader<DismissTopOverlay>,
    mut overlays: Query<
        (
            Entity,
            &mut OverlayOpen,
            Option<&OverlayLayer>,
            Option<&OverlayBehavior>,
            Option<&OverlayPreviousFocus>,
        ),
        With<Overlay>,
    >,
    mut closed: MessageWriter<OverlayClosed>,
    mut commands: Commands,
) {
    for _ in requests.read() {
        let top = overlays
            .iter()
            .filter(|(_, open, _, _, _)| open.0)
            .max_by_key(|(_, _, layer, _, _)| layer.map_or(0, |value| value.0))
            .map(|(entity, _, _, behavior, previous)| {
                (
                    entity,
                    behavior.copied().unwrap_or_default(),
                    previous.map(|item| item.0),
                )
            });
        let Some((entity, behavior, previous)) = top else {
            continue;
        };
        if !behavior.dismiss_on_escape {
            continue;
        }
        if let Ok((_, mut open, _, _, _)) = overlays.get_mut(entity) {
            open.0 = false;
        }
        commands.entity(entity).remove::<OverlayPreviousFocus>();
        closed.write(OverlayClosed {
            overlay: entity,
            restore_focus: behavior.restore_focus.then_some(previous).flatten(),
        });
    }
}

fn dismiss_outside(
    mut requests: PopulatedMessageReader<DismissOutsideOverlay>,
    mut overlays: Query<
        (
            Entity,
            &mut OverlayOpen,
            Option<&OverlayLayer>,
            Option<&OverlayBehavior>,
            Option<&OverlayBounds>,
            Option<&OverlayPreviousFocus>,
        ),
        With<Overlay>,
    >,
    mut closed: MessageWriter<OverlayClosed>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let top = overlays
            .iter()
            .filter(|(_, open, _, _, _, _)| open.0)
            .max_by_key(|(_, _, layer, _, _, _)| layer.map_or(0, |value| value.0))
            .map(|(entity, _, _, behavior, bounds, previous)| {
                (
                    entity,
                    behavior.copied().unwrap_or_default(),
                    bounds.copied(),
                    previous.map(|item| item.0),
                )
            });
        let Some((entity, behavior, bounds, previous)) = top else {
            continue;
        };
        if !behavior.dismiss_on_outside
            || bounds.is_some_and(|rect| {
                request.point.x >= rect.x
                    && request.point.x <= rect.x + rect.width
                    && request.point.y >= rect.y
                    && request.point.y <= rect.y + rect.height
            })
        {
            continue;
        }
        if let Ok((_, mut open, _, _, _, _)) = overlays.get_mut(entity) {
            open.0 = false;
        }
        commands.entity(entity).remove::<OverlayPreviousFocus>();
        closed.write(OverlayClosed {
            overlay: entity,
            restore_focus: behavior.restore_focus.then_some(previous).flatten(),
        });
    }
}

fn move_surface(
    mut requests: PopulatedMessageReader<MoveOverlay>,
    mut overlays: Query<&mut OverlayPlacement, With<Overlay>>,
) {
    for request in requests.read() {
        if let Ok(mut placement) = overlays.get_mut(request.overlay) {
            *placement = request.placement;
        }
    }
}

fn resize_surface(
    mut requests: PopulatedMessageReader<ResizeOverlay>,
    mut overlays: Query<&mut OverlaySize, With<Overlay>>,
) {
    for request in requests.read() {
        if let Ok(mut size) = overlays.get_mut(request.overlay) {
            size.width = request.width.max(0.0);
            size.height = request.height.max(0.0);
        }
    }
}
