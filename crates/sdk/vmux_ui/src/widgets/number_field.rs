use bevy_app::{App, Update};
use bevy_ecs::prelude::*;

use vmux_ecs::Disabled;

#[vmux_ecs::plugin(configure)]
pub struct NumberFieldPlugin;

impl NumberFieldPlugin {
    fn configure(&self, app: &mut App) {
        app.add_message::<NumberFieldSetRequest>()
            .add_message::<NumberFieldStepRequest>()
            .add_message::<NumberFieldBoundsRequest>()
            .configure_sets(Update, NumberFieldSet::Apply)
            .add_systems(
                Update,
                (set_value, step_value, set_bounds)
                    .chain()
                    .in_set(NumberFieldSet::Apply),
            );
    }
}

#[vmux_ecs::system_set]
pub enum NumberFieldSet {
    Apply,
}

#[derive(Component, Clone, Debug, PartialEq)]
pub struct NumberFieldEntry {
    pub id: String,
    pub min: f64,
    pub max: f64,
    pub step: f64,
    pub value: f64,
    pub precision: u8,
}

#[derive(Message, Clone, Debug, PartialEq)]
pub struct NumberFieldSetRequest {
    pub id: String,
    pub value: f64,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct NumberFieldStepRequest {
    pub id: String,
    pub steps: i32,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct NumberFieldBoundsRequest {
    pub id: String,
    pub to_max: bool,
}

fn set_value(
    mut requests: MessageReader<NumberFieldSetRequest>,
    mut fields: Query<(&mut NumberFieldEntry, Has<Disabled>)>,
) {
    for request in requests.read() {
        if !request.value.is_finite() {
            continue;
        }
        for (mut field, disabled) in &mut fields {
            if disabled
                || field.id != request.id
                || !field.min.is_finite()
                || !field.max.is_finite()
            {
                continue;
            }
            let (min, max) = if field.min <= field.max {
                (field.min, field.max)
            } else {
                (field.max, field.min)
            };
            let factor = 10_f64.powi(i32::from(field.precision.min(6)));
            let clamped = request.value.clamp(min, max);
            field.value = ((clamped * factor).round() / factor).clamp(min, max);
        }
    }
}

fn step_value(
    mut requests: MessageReader<NumberFieldStepRequest>,
    mut fields: Query<(&mut NumberFieldEntry, Has<Disabled>)>,
) {
    for request in requests.read() {
        for (mut field, disabled) in &mut fields {
            if disabled
                || field.id != request.id
                || !field.min.is_finite()
                || !field.max.is_finite()
            {
                continue;
            }
            let (min, max) = if field.min <= field.max {
                (field.min, field.max)
            } else {
                (field.max, field.min)
            };
            let step = if field.step.is_finite() && field.step > 0.0 {
                field.step
            } else {
                1.0
            };
            let factor = 10_f64.powi(i32::from(field.precision.min(6)));
            let raw = (field.value + f64::from(request.steps) * step).clamp(min, max);
            field.value = ((raw * factor).round() / factor).clamp(min, max);
        }
    }
}

fn set_bounds(
    mut requests: MessageReader<NumberFieldBoundsRequest>,
    mut fields: Query<(&mut NumberFieldEntry, Has<Disabled>)>,
) {
    for request in requests.read() {
        for (mut field, disabled) in &mut fields {
            if disabled
                || field.id != request.id
                || !field.min.is_finite()
                || !field.max.is_finite()
            {
                continue;
            }
            let (min, max) = if field.min <= field.max {
                (field.min, field.max)
            } else {
                (field.max, field.min)
            };
            field.value = if request.to_max { max } else { min };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn number_field_clamps_steps_rounds_precision_and_respects_disabled() {
        let mut app = App::new();
        app.add_plugins(NumberFieldPlugin);

        let entity = app
            .world_mut()
            .spawn(NumberFieldEntry {
                id: "font".into(),
                min: 8.0,
                max: 24.0,
                step: 0.5,
                value: 13.0,
                precision: 1,
            })
            .id();

        app.world_mut().write_message(NumberFieldStepRequest {
            id: "font".into(),
            steps: 3,
        });
        app.update();
        assert_eq!(
            app.world().get::<NumberFieldEntry>(entity).unwrap().value,
            14.5
        );

        app.world_mut().write_message(NumberFieldSetRequest {
            id: "font".into(),
            value: 99.0,
        });
        app.update();
        assert_eq!(
            app.world().get::<NumberFieldEntry>(entity).unwrap().value,
            24.0
        );

        app.world_mut().write_message(NumberFieldBoundsRequest {
            id: "font".into(),
            to_max: false,
        });
        app.update();
        assert_eq!(
            app.world().get::<NumberFieldEntry>(entity).unwrap().value,
            8.0
        );
    }
}
