#[cfg(feature = "geometry")]
use bevy_app::PostUpdate;
use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::Active;

use crate::{Hierarchy, Pane, SelectionChanged, WorkspaceZoomed};

use super::{
    CloseExternalSurface, CloseExternalSurfacePane, ConfigureExternalSurface,
    ExternalSurfaceBounds, ExternalSurfaceId, ExternalSurfacePane, ExternalSurfaceSet,
    ExternalSurfaceState, LastConfiguredSurface,
};

pub(super) struct ExternalSurfaceSyncPlugin;

impl Plugin for ExternalSurfaceSyncPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (ApplyPhase::State, ApplyPhase::Close)
                .chain()
                .in_set(ExternalSurfaceSet::Apply),
        )
        .add_systems(Update, (focus, zoom).chain().in_set(ApplyPhase::State))
        .add_systems(
            Update,
            (close_pane, detect_removed_pane, ApplyDeferred)
                .chain()
                .in_set(ApplyPhase::Close),
        )
        .add_systems(Update, emit_configure.in_set(ExternalSurfaceSet::Configure));
        #[cfg(feature = "geometry")]
        app.add_systems(
            PostUpdate,
            (computed_bounds, emit_configure)
                .chain()
                .in_set(ExternalSurfaceSet::Geometry),
        );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ApplyPhase {
    State,
    Close,
}

fn focus(
    mut selected: PopulatedMessageReader<SelectionChanged>,
    surfaces: Query<&ExternalSurfacePane>,
    hierarchy: Hierarchy,
    mut commands: Commands,
) {
    for event in selected.read() {
        for link in &surfaces {
            if !hierarchy.contains(event.root, link.0) {
                continue;
            }
            if link.0 == event.pane {
                commands.entity(link.0).insert(Active);
            } else {
                commands.entity(link.0).remove::<Active>();
            }
        }
    }
}

fn zoom(
    mut surfaces: Populated<(&ExternalSurfacePane, &mut ExternalSurfaceState)>,
    zoomed: Query<&WorkspaceZoomed, With<Pane>>,
) {
    for (link, mut state) in &mut surfaces {
        if matches!(
            *state,
            ExternalSurfaceState::Fullscreen | ExternalSurfaceState::Closing
        ) {
            continue;
        }
        let is_zoomed = zoomed.get(link.0).is_ok_and(|value| value.0);
        let desired = if is_zoomed {
            ExternalSurfaceState::Maximized
        } else {
            ExternalSurfaceState::Mapped
        };
        if *state != desired {
            *state = desired;
        }
    }
}

fn close_pane(
    mut requests: PopulatedMessageReader<CloseExternalSurfacePane>,
    mut surfaces: Query<(
        &ExternalSurfaceId,
        &ExternalSurfacePane,
        &mut ExternalSurfaceState,
    )>,
    mut closed: MessageWriter<CloseExternalSurface>,
) {
    for request in requests.read() {
        for (surface_id, link, mut state) in &mut surfaces {
            if link.0 != request.pane || *state == ExternalSurfaceState::Closing {
                continue;
            }
            *state = ExternalSurfaceState::Closing;
            closed.write(CloseExternalSurface {
                surface_id: *surface_id,
                pane: link.0,
            });
        }
    }
}

fn detect_removed_pane(
    mut surfaces: Populated<(
        &ExternalSurfaceId,
        &ExternalSurfacePane,
        &mut ExternalSurfaceState,
    )>,
    panes: Query<(), With<Pane>>,
    mut closed: MessageWriter<CloseExternalSurface>,
) {
    for (surface_id, link, mut state) in &mut surfaces {
        if *state == ExternalSurfaceState::Closing || panes.contains(link.0) {
            continue;
        }
        *state = ExternalSurfaceState::Closing;
        closed.write(CloseExternalSurface {
            surface_id: *surface_id,
            pane: link.0,
        });
    }
}

#[cfg(feature = "geometry")]
fn computed_bounds(
    mut surfaces: Populated<(&ExternalSurfacePane, &mut ExternalSurfaceBounds)>,
    computed: Populated<&vmux_flex::ComputedNode, (With<Pane>, Changed<vmux_flex::ComputedNode>)>,
) {
    for (link, mut bounds) in &mut surfaces {
        let Ok(node) = computed.get(link.0) else {
            continue;
        };
        if !node.size.is_finite()
            || node.size.x <= 0.0
            || node.size.y <= 0.0
            || !node.inverse_scale_factor.is_finite()
            || node.inverse_scale_factor <= 0.0
        {
            continue;
        }
        let logical = vmux_flex::LogicalComputedNode::from(node).0;
        let min = vmux_flex::NodeRect::from(logical).min();
        if !min.is_finite() || !logical.size.is_finite() {
            continue;
        }
        let next = ExternalSurfaceBounds {
            x: min.x.round() as i32,
            y: min.y.round() as i32,
            width: logical.size.x.max(0.0).round() as u32,
            height: logical.size.y.max(0.0).round() as u32,
            scale_factor: 1.0 / node.inverse_scale_factor,
        };
        if *bounds != next {
            *bounds = next;
        }
    }
}

fn emit_configure(
    mut surfaces: Populated<(
        Entity,
        &ExternalSurfaceId,
        &ExternalSurfaceBounds,
        &ExternalSurfaceState,
        &ExternalSurfacePane,
        Option<&mut LastConfiguredSurface>,
    )>,
    active_panes: Query<(), (With<Pane>, With<Active>)>,
    mut configure: MessageWriter<ConfigureExternalSurface>,
    mut commands: Commands,
) {
    for (entity, surface_id, bounds, state, link, last) in &mut surfaces {
        if *state == ExternalSurfaceState::Closing {
            continue;
        }
        let activated = active_panes.contains(link.0);
        let maximized = *state == ExternalSurfaceState::Maximized;
        let fullscreen = *state == ExternalSurfaceState::Fullscreen;
        let next = LastConfiguredSurface {
            bounds: *bounds,
            state: *state,
            activated,
            maximized,
            fullscreen,
        };
        if let Some(mut previous) = last {
            if *previous == next {
                continue;
            }
            *previous = next;
        } else {
            commands.entity(entity).insert(next);
        }
        configure.write(ConfigureExternalSurface {
            surface_id: *surface_id,
            pane: link.0,
            bounds: *bounds,
            state: *state,
            activated,
            maximized,
            fullscreen,
        });
    }
}
