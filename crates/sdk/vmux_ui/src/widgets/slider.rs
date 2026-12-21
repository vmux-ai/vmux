use bevy_app::{App, Update};
use bevy_ecs::prelude::*;

use vmux_ecs::Disabled;

#[vmux_ecs::plugin(configure)]
pub struct SliderPlugin;

impl SliderPlugin {
    fn configure(&self, app: &mut App) {
        app.add_message::<SliderSetValueRequest>()
            .add_message::<SliderSetRangeEndRequest>()
            .add_message::<SliderStepRequest>()
            .add_message::<SliderSetBoundsRequest>()
            .configure_sets(Update, SliderSet::Apply)
            .add_systems(
                Update,
                (set_value, set_range_end, step_value, set_bounds)
                    .chain()
                    .in_set(SliderSet::Apply),
            );
    }
}

#[vmux_ecs::system_set]
pub enum SliderSet {
    Apply,
}

#[derive(Component, Clone, Debug, PartialEq)]
pub struct SliderEntry {
    pub id: String,
    pub min: f64,
    pub max: f64,
    pub step: f64,
    pub value: f64,
    pub range_end: Option<f64>,
}

#[derive(Message, Clone, Debug, PartialEq)]
pub struct SliderSetValueRequest {
    pub id: String,
    pub value: f64,
}

#[derive(Message, Clone, Debug, PartialEq)]
pub struct SliderSetRangeEndRequest {
    pub id: String,
    pub range_end: f64,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct SliderStepRequest {
    pub id: String,
    pub steps: i32,
    pub adjust_end: bool,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct SliderSetBoundsRequest {
    pub id: String,
    pub to_max: bool,
    pub adjust_end: bool,
}

fn set_value(
    mut requests: MessageReader<SliderSetValueRequest>,
    mut sliders: Query<(&mut SliderEntry, Has<Disabled>)>,
) {
    for request in requests.read() {
        if !request.value.is_finite() {
            continue;
        }
        for (mut slider, disabled) in &mut sliders {
            if disabled
                || slider.id != request.id
                || !slider.min.is_finite()
                || !slider.max.is_finite()
            {
                continue;
            }
            let (min, max) = if slider.min <= slider.max {
                (slider.min, slider.max)
            } else {
                (slider.max, slider.min)
            };
            let step = if slider.step.is_finite() && slider.step > 0.0 {
                slider.step
            } else {
                1.0
            };
            let upper = slider.range_end.map_or(max, |end| {
                if end.is_finite() {
                    end.clamp(min, max)
                } else {
                    max
                }
            });
            let clamped = request.value.clamp(min, upper);
            let steps = ((clamped - min) / step).round();
            slider.value = (min + steps * step).clamp(min, upper);
        }
    }
}

fn set_range_end(
    mut requests: MessageReader<SliderSetRangeEndRequest>,
    mut sliders: Query<(&mut SliderEntry, Has<Disabled>)>,
) {
    for request in requests.read() {
        if !request.range_end.is_finite() {
            continue;
        }
        for (mut slider, disabled) in &mut sliders {
            if disabled
                || slider.id != request.id
                || slider.range_end.is_none()
                || !slider.min.is_finite()
                || !slider.max.is_finite()
            {
                continue;
            }
            let (min, max) = if slider.min <= slider.max {
                (slider.min, slider.max)
            } else {
                (slider.max, slider.min)
            };
            let step = if slider.step.is_finite() && slider.step > 0.0 {
                slider.step
            } else {
                1.0
            };
            let lower = if slider.value.is_finite() {
                slider.value.clamp(min, max)
            } else {
                min
            };
            let clamped = request.range_end.clamp(lower, max);
            let steps = ((clamped - lower) / step).round();
            slider.range_end = Some((lower + steps * step).clamp(lower, max));
        }
    }
}

fn step_value(
    mut requests: MessageReader<SliderStepRequest>,
    mut sliders: Query<(&mut SliderEntry, Has<Disabled>)>,
) {
    for request in requests.read() {
        for (mut slider, disabled) in &mut sliders {
            if disabled
                || slider.id != request.id
                || !slider.min.is_finite()
                || !slider.max.is_finite()
            {
                continue;
            }
            let (min, max) = if slider.min <= slider.max {
                (slider.min, slider.max)
            } else {
                (slider.max, slider.min)
            };
            let step = if slider.step.is_finite() && slider.step > 0.0 {
                slider.step
            } else {
                1.0
            };
            let delta = f64::from(request.steps) * step;
            let safe_value = if slider.value.is_finite() {
                slider.value.clamp(min, max)
            } else {
                min
            };
            if request.adjust_end {
                if let Some(end) = slider.range_end {
                    let safe_end = if end.is_finite() {
                        end.clamp(safe_value, max)
                    } else {
                        max
                    };
                    let clamped = (safe_end + delta).clamp(safe_value, max);
                    let steps = ((clamped - safe_value) / step).round();
                    slider.range_end = Some((safe_value + steps * step).clamp(safe_value, max));
                }
            } else {
                let upper = slider.range_end.map_or(max, |end| {
                    if end.is_finite() {
                        end.clamp(min, max)
                    } else {
                        max
                    }
                });
                let clamped = (safe_value + delta).clamp(min, upper);
                let steps = ((clamped - min) / step).round();
                slider.value = (min + steps * step).clamp(min, upper);
            }
        }
    }
}

fn set_bounds(
    mut requests: MessageReader<SliderSetBoundsRequest>,
    mut sliders: Query<(&mut SliderEntry, Has<Disabled>)>,
) {
    for request in requests.read() {
        for (mut slider, disabled) in &mut sliders {
            if disabled
                || slider.id != request.id
                || !slider.min.is_finite()
                || !slider.max.is_finite()
            {
                continue;
            }
            let (min, max) = if slider.min <= slider.max {
                (slider.min, slider.max)
            } else {
                (slider.max, slider.min)
            };
            if request.adjust_end {
                if slider.range_end.is_some() {
                    let lower = if slider.value.is_finite() {
                        slider.value.clamp(min, max)
                    } else {
                        min
                    };
                    slider.range_end = Some(if request.to_max { max } else { lower });
                }
            } else {
                let upper = slider.range_end.map_or(max, |end| {
                    if end.is_finite() {
                        end.clamp(min, max)
                    } else {
                        max
                    }
                });
                slider.value = if request.to_max { upper } else { min };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slider_snaps_clamps_steps_and_enforces_range_ordering() {
        let mut app = App::new();
        app.add_plugins(SliderPlugin);

        let entity = app
            .world_mut()
            .spawn(SliderEntry {
                id: "budget".into(),
                min: 0.0,
                max: 100.0,
                step: 5.0,
                value: 20.0,
                range_end: Some(70.0),
            })
            .id();

        app.world_mut().write_message(SliderSetValueRequest {
            id: "budget".into(),
            value: 83.0,
        });
        app.update();
        assert_eq!(app.world().get::<SliderEntry>(entity).unwrap().value, 70.0);

        app.world_mut().write_message(SliderStepRequest {
            id: "budget".into(),
            steps: -2,
            adjust_end: false,
        });
        app.world_mut().write_message(SliderStepRequest {
            id: "budget".into(),
            steps: 3,
            adjust_end: true,
        });
        app.update();
        let entry = app.world().get::<SliderEntry>(entity).unwrap();
        assert_eq!(entry.value, 60.0);
        assert_eq!(entry.range_end, Some(85.0));

        app.world_mut().write_message(SliderSetBoundsRequest {
            id: "budget".into(),
            to_max: false,
            adjust_end: false,
        });
        app.world_mut().write_message(SliderSetBoundsRequest {
            id: "budget".into(),
            to_max: true,
            adjust_end: true,
        });
        app.update();
        let entry = app.world().get::<SliderEntry>(entity).unwrap();
        assert_eq!(entry.value, 0.0);
        assert_eq!(entry.range_end, Some(100.0));
    }

    #[test]
    fn disabled_slider_ignores_mutations() {
        let mut app = App::new();
        app.add_plugins(SliderPlugin);
        let entity = app
            .world_mut()
            .spawn((
                SliderEntry {
                    id: "vol".into(),
                    min: 0.0,
                    max: 10.0,
                    step: 1.0,
                    value: 4.0,
                    range_end: None,
                },
                Disabled,
            ))
            .id();

        app.world_mut().write_message(SliderSetValueRequest {
            id: "vol".into(),
            value: 9.0,
        });
        app.update();
        assert_eq!(app.world().get::<SliderEntry>(entity).unwrap().value, 4.0);
    }
}
