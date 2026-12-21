use bevy_app::{App, Update};
use bevy_ecs::prelude::*;

#[vmux_ecs::plugin(configure)]
pub struct SplitPlugin;

impl SplitPlugin {
    fn configure(&self, app: &mut App) {
        app.add_message::<SplitResizeRequest>()
            .add_message::<SplitResetRequest>()
            .configure_sets(Update, SplitSet::Apply)
            .add_systems(Update, (resize, reset).chain().in_set(SplitSet::Apply));
    }
}

#[vmux_ecs::system_set]
pub enum SplitSet {
    Apply,
}

#[derive(Component, Clone, Debug, PartialEq, Eq, Hash)]
pub struct SplitPaneKey {
    pub id: String,
}

#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct SplitRatio {
    pub ratio: f32,
    pub default_ratio: f32,
    pub min_ratio: f32,
    pub max_ratio: f32,
}

impl Default for SplitRatio {
    fn default() -> Self {
        Self {
            ratio: 0.5,
            default_ratio: 0.5,
            min_ratio: 0.15,
            max_ratio: 0.85,
        }
    }
}

#[derive(Message, Clone, Debug, PartialEq)]
pub struct SplitResizeRequest {
    pub id: String,
    pub ratio: f32,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct SplitResetRequest {
    pub id: String,
}

fn resize(
    mut requests: MessageReader<SplitResizeRequest>,
    mut panes: Query<(&SplitPaneKey, &mut SplitRatio)>,
) {
    for request in requests.read() {
        if !request.ratio.is_finite() {
            continue;
        }
        for (key, mut split) in &mut panes {
            if key.id != request.id {
                continue;
            }
            let min = if split.min_ratio.is_finite() {
                split.min_ratio.clamp(0.05, 0.95)
            } else {
                0.15
            };
            let max = if split.max_ratio.is_finite() {
                split.max_ratio.clamp(min, 0.95)
            } else {
                0.85_f32.max(min)
            };
            split.ratio = request.ratio.clamp(min, max);
        }
    }
}

fn reset(
    mut requests: MessageReader<SplitResetRequest>,
    mut panes: Query<(&SplitPaneKey, &mut SplitRatio)>,
) {
    for request in requests.read() {
        for (key, mut split) in &mut panes {
            if key.id != request.id {
                continue;
            }
            let min = if split.min_ratio.is_finite() {
                split.min_ratio.clamp(0.05, 0.95)
            } else {
                0.15
            };
            let max = if split.max_ratio.is_finite() {
                split.max_ratio.clamp(min, 0.95)
            } else {
                0.85_f32.max(min)
            };
            let default = if split.default_ratio.is_finite() {
                split.default_ratio
            } else {
                0.5
            };
            split.ratio = default.clamp(min, max);
        }
    }
}
