use std::collections::{HashMap, HashSet};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::Dirty;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum FormInputPhase {
    Field,
    Status,
}

pub struct FormPlugin;

impl Plugin for FormPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<FormRegisterFieldRequest>()
            .add_message::<FormChangeFieldRequest>()
            .add_message::<FormBlurFieldRequest>()
            .add_message::<FormSetErrorRequest>()
            .add_message::<FormValidateRequest>()
            .add_message::<FormSubmitRequest>()
            .add_message::<FormCompleteSubmitRequest>()
            .add_message::<FormResetRequest>()
            .add_message::<FormSubmitted>()
            .configure_sets(
                Update,
                (FormSet::Input, FormSet::Validate, FormSet::Submit).chain(),
            )
            .configure_sets(
                Update,
                (FormInputPhase::Field, FormInputPhase::Status)
                    .chain()
                    .in_set(FormSet::Input),
            )
            .add_systems(
                Update,
                (register_field, change_field, blur_field)
                    .chain()
                    .in_set(FormInputPhase::Field),
            )
            .add_systems(
                Update,
                (set_error, reset).chain().in_set(FormInputPhase::Status),
            )
            .add_systems(Update, validate.in_set(FormSet::Validate))
            .add_systems(
                Update,
                (submit, complete_submit).chain().in_set(FormSet::Submit),
            );
    }
}

#[vmux_ecs::system_set]
pub enum FormSet {
    Input,
    Validate,
    Submit,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FormStatus {
    #[default]
    Idle,
    Submitting,
    Submitted,
    Invalid,
}

#[derive(Component, Clone, Debug, PartialEq, Eq, Hash)]
pub struct FormKey {
    pub id: String,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FormState {
    pub status: FormStatus,
    pub submit_count: u32,
    pub valid: bool,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct FormFieldEntry {
    pub form_id: String,
    pub name: String,
    pub value: String,
    pub initial_value: String,
    pub required: bool,
    pub min_len: Option<usize>,
    pub max_len: Option<usize>,
    pub error: Option<String>,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FormFieldTouched;

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct FormRegisterFieldRequest {
    pub form_id: String,
    pub name: String,
    pub initial_value: String,
    pub required: bool,
    pub min_len: Option<usize>,
    pub max_len: Option<usize>,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct FormChangeFieldRequest {
    pub form_id: String,
    pub name: String,
    pub value: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct FormBlurFieldRequest {
    pub form_id: String,
    pub name: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct FormSetErrorRequest {
    pub form_id: String,
    pub name: String,
    pub error: Option<String>,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct FormValidateRequest {
    pub form_id: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct FormSubmitRequest {
    pub form_id: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct FormCompleteSubmitRequest {
    pub form_id: String,
    pub succeeded: bool,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct FormResetRequest {
    pub form_id: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct FormSubmitted {
    pub form_id: String,
    pub values: Vec<(String, String)>,
}

fn register_field(
    mut requests: MessageReader<FormRegisterFieldRequest>,
    forms: Query<&FormKey>,
    mut fields: Query<(Entity, &mut FormFieldEntry)>,
    mut commands: Commands,
) {
    let mut known_forms: HashSet<String> = forms.iter().map(|key| key.id.clone()).collect();
    let mut spawned_fields: HashMap<(String, String), Entity> = HashMap::new();
    for request in requests.read() {
        if known_forms.insert(request.form_id.clone()) {
            commands.spawn((
                FormKey {
                    id: request.form_id.clone(),
                },
                FormState {
                    status: FormStatus::Idle,
                    submit_count: 0,
                    valid: true,
                },
            ));
        }
        let mut updated = false;
        for (entity, mut field) in &mut fields {
            if field.form_id == request.form_id && field.name == request.name {
                field.value = request.initial_value.clone();
                field.initial_value = request.initial_value.clone();
                field.required = request.required;
                field.min_len = request.min_len;
                field.max_len = request.max_len;
                field.error = None;
                commands
                    .entity(entity)
                    .remove::<(Dirty<FormFieldEntry>, FormFieldTouched)>();
                updated = true;
                break;
            }
        }
        if !updated {
            let entry = FormFieldEntry {
                form_id: request.form_id.clone(),
                name: request.name.clone(),
                value: request.initial_value.clone(),
                initial_value: request.initial_value.clone(),
                required: request.required,
                min_len: request.min_len,
                max_len: request.max_len,
                error: None,
            };
            let field_key = (request.form_id.clone(), request.name.clone());
            if let Some(&entity) = spawned_fields.get(&field_key) {
                commands.entity(entity).insert(entry);
            } else {
                let entity = commands.spawn(entry).id();
                spawned_fields.insert(field_key, entity);
            }
        }
    }
}

fn change_field(
    mut requests: MessageReader<FormChangeFieldRequest>,
    mut fields: Query<(Entity, &mut FormFieldEntry, Has<Dirty<FormFieldEntry>>)>,
    mut forms: Query<(&FormKey, &mut FormState)>,
    mut commands: Commands,
) {
    let mut dirty_changes: HashMap<Entity, (bool, bool)> = HashMap::new();
    for request in requests.read() {
        for (entity, mut field, is_dirty) in &mut fields {
            if field.form_id != request.form_id || field.name != request.name {
                continue;
            }
            field.value = request.value.clone();
            field.error = None;
            let now_dirty = field.value != field.initial_value;
            dirty_changes
                .entry(entity)
                .and_modify(|(_, desired)| *desired = now_dirty)
                .or_insert((is_dirty, now_dirty));
        }
        for (key, mut state) in &mut forms {
            if key.id == request.form_id && state.status == FormStatus::Invalid {
                state.status = FormStatus::Idle;
            }
        }
    }
    for (entity, (was_dirty, now_dirty)) in dirty_changes {
        if now_dirty && !was_dirty {
            commands
                .entity(entity)
                .insert(Dirty::<FormFieldEntry>::default());
        } else if !now_dirty && was_dirty {
            commands.entity(entity).remove::<Dirty<FormFieldEntry>>();
        }
    }
}

fn blur_field(
    mut requests: MessageReader<FormBlurFieldRequest>,
    fields: Query<(Entity, &FormFieldEntry, Has<FormFieldTouched>)>,
    mut commands: Commands,
) {
    for request in requests.read() {
        for (entity, field, is_touched) in &fields {
            if field.form_id == request.form_id && field.name == request.name && !is_touched {
                commands.entity(entity).insert(FormFieldTouched);
            }
        }
    }
}

fn set_error(
    mut requests: MessageReader<FormSetErrorRequest>,
    mut fields: Query<&mut FormFieldEntry>,
    mut forms: Query<(&FormKey, &mut FormState)>,
) {
    for request in requests.read() {
        for mut field in &mut fields {
            if field.form_id == request.form_id && field.name == request.name {
                field.error = request.error.clone();
            }
        }
        let all_valid = fields
            .iter()
            .filter(|field| field.form_id == request.form_id)
            .all(|field| field.error.is_none());
        for (key, mut state) in &mut forms {
            if key.id == request.form_id {
                state.valid = all_valid;
                if !all_valid {
                    state.status = FormStatus::Invalid;
                } else if state.status == FormStatus::Invalid {
                    state.status = FormStatus::Idle;
                }
            }
        }
    }
}

fn reset(
    mut requests: MessageReader<FormResetRequest>,
    mut fields: Query<(Entity, &mut FormFieldEntry)>,
    mut forms: Query<(&FormKey, &mut FormState)>,
    mut commands: Commands,
) {
    for request in requests.read() {
        for (entity, mut field) in &mut fields {
            if field.form_id != request.form_id {
                continue;
            }
            field.value = field.initial_value.clone();
            field.error = None;
            commands
                .entity(entity)
                .remove::<(Dirty<FormFieldEntry>, FormFieldTouched)>();
        }
        for (key, mut state) in &mut forms {
            if key.id == request.form_id {
                state.status = FormStatus::Idle;
                state.valid = true;
            }
        }
    }
}

fn validate(
    mut requests: MessageReader<FormValidateRequest>,
    mut fields: Query<&mut FormFieldEntry>,
    mut forms: Query<(&FormKey, &mut FormState)>,
) {
    for request in requests.read() {
        let mut all_valid = true;
        for mut field in &mut fields {
            if field.form_id != request.form_id {
                continue;
            }
            let len = field.value.trim().chars().count();
            let err = if field.required && len == 0 {
                Some("required".to_string())
            } else if let Some(min) = field.min_len
                && len < min
            {
                Some(format!("min_len:{min}"))
            } else if let Some(max) = field.max_len
                && len > max
            {
                Some(format!("max_len:{max}"))
            } else {
                None
            };
            if err.is_some() {
                all_valid = false;
            }
            field.error = err;
        }
        for (key, mut state) in &mut forms {
            if key.id == request.form_id {
                state.valid = all_valid;
                if !all_valid {
                    state.status = FormStatus::Invalid;
                } else if state.status == FormStatus::Invalid {
                    state.status = FormStatus::Idle;
                }
            }
        }
    }
}

fn submit(
    mut requests: MessageReader<FormSubmitRequest>,
    mut fields: Query<(Entity, &mut FormFieldEntry)>,
    mut forms: Query<(&FormKey, &mut FormState)>,
    mut submitted: MessageWriter<FormSubmitted>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let mut all_valid = true;
        let mut values = Vec::new();
        for (entity, mut field) in &mut fields {
            if field.form_id != request.form_id {
                continue;
            }
            commands.entity(entity).insert(FormFieldTouched);
            let len = field.value.trim().chars().count();
            let err = if field.required && len == 0 {
                Some("required".to_string())
            } else if let Some(min) = field.min_len
                && len < min
            {
                Some(format!("min_len:{min}"))
            } else if let Some(max) = field.max_len
                && len > max
            {
                Some(format!("max_len:{max}"))
            } else {
                field.error.clone()
            };
            if err.is_some() {
                all_valid = false;
            }
            field.error = err;
            values.push((field.name.clone(), field.value.clone()));
        }
        for (key, mut state) in &mut forms {
            if key.id != request.form_id {
                continue;
            }
            state.valid = all_valid;
            state.submit_count = state.submit_count.saturating_add(1);
            if all_valid {
                state.status = FormStatus::Submitting;
                submitted.write(FormSubmitted {
                    form_id: request.form_id.clone(),
                    values: values.clone(),
                });
            } else {
                state.status = FormStatus::Invalid;
            }
        }
    }
}

fn complete_submit(
    mut requests: MessageReader<FormCompleteSubmitRequest>,
    mut forms: Query<(&FormKey, &mut FormState)>,
) {
    for request in requests.read() {
        for (key, mut state) in &mut forms {
            if key.id == request.form_id {
                state.status = if request.succeeded {
                    FormStatus::Submitted
                } else {
                    FormStatus::Invalid
                };
            }
        }
    }
}
