use std::collections::HashMap;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;

use vmux_ecs::{Disabled, Order};

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ComboboxPhase {
    Filter,
    Selection,
}

pub struct ComboboxPlugin;

impl Plugin for ComboboxPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<ComboboxSetOpenRequest>()
            .add_message::<ComboboxSetQueryRequest>()
            .add_message::<ComboboxToggleSelectRequest>()
            .add_message::<ComboboxClearSelectionRequest>()
            .add_message::<ComboboxStepHighlightRequest>()
            .configure_sets(Update, ComboboxSet::Apply)
            .configure_sets(
                Update,
                (ComboboxPhase::Filter, ComboboxPhase::Selection)
                    .chain()
                    .in_set(ComboboxSet::Apply),
            )
            .add_systems(
                Update,
                (set_open, set_query).chain().in_set(ComboboxPhase::Filter),
            )
            .add_systems(
                Update,
                (toggle_select, clear_selection, step_highlight)
                    .chain()
                    .in_set(ComboboxPhase::Selection),
            );
    }
}

#[vmux_ecs::system_set]
pub enum ComboboxSet {
    Apply,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ComboboxMode {
    #[default]
    Single,
    Multiple,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ComboboxStepDirection {
    #[default]
    Next,
    Previous,
    First,
    Last,
}

#[derive(Component, Clone, Debug, PartialEq, Eq, Hash)]
pub struct ComboboxEntry {
    pub id: String,
    pub mode: ComboboxMode,
    pub open: bool,
    pub query: String,
    pub highlighted: Option<String>,
}

#[derive(Component, Clone, Debug, PartialEq, Eq, Hash)]
pub struct ComboboxOption {
    pub combobox_id: String,
    pub value: String,
    pub label: String,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ComboboxSelected;

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct ComboboxSetOpenRequest {
    pub id: String,
    pub open: bool,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct ComboboxSetQueryRequest {
    pub id: String,
    pub query: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct ComboboxToggleSelectRequest {
    pub id: String,
    pub value: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct ComboboxClearSelectionRequest {
    pub id: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct ComboboxStepHighlightRequest {
    pub id: String,
    pub direction: ComboboxStepDirection,
}

#[derive(QueryData)]
struct ComboboxOptionQuery {
    entity: Entity,
    option: &'static ComboboxOption,
    order: Option<&'static Order>,
    selected: Has<ComboboxSelected>,
    disabled: Has<Disabled>,
}

fn set_open(
    mut requests: MessageReader<ComboboxSetOpenRequest>,
    mut boxes: Query<&mut ComboboxEntry>,
) {
    for request in requests.read() {
        for mut entry in &mut boxes {
            if entry.id == request.id {
                entry.open = request.open;
                if !request.open {
                    entry.highlighted = None;
                }
            }
        }
    }
}

fn set_query(
    mut requests: MessageReader<ComboboxSetQueryRequest>,
    mut boxes: Query<&mut ComboboxEntry>,
    options: Query<ComboboxOptionQuery>,
) {
    for request in requests.read() {
        let needle = request.query.trim().to_lowercase();
        let mut matching: Vec<(u32, Entity, String)> = options
            .iter()
            .filter_map(|item| {
                if item.disabled || item.option.combobox_id != request.id {
                    return None;
                }
                if needle.is_empty() || item.option.label.to_lowercase().contains(&needle) {
                    Some((
                        item.order.map_or(u32::MAX, |value| value.0),
                        item.entity,
                        item.option.value.clone(),
                    ))
                } else {
                    None
                }
            })
            .collect();
        matching.sort_by_key(|(order, entity, _)| (*order, entity.index()));
        let first_match = matching.first().map(|(_, _, value)| value.clone());
        for mut entry in &mut boxes {
            if entry.id == request.id {
                entry.query = request.query.clone();
                entry.open = true;
                entry.highlighted = first_match.clone();
            }
        }
    }
}

fn toggle_select(
    mut requests: MessageReader<ComboboxToggleSelectRequest>,
    mut boxes: Query<&mut ComboboxEntry>,
    options: Query<ComboboxOptionQuery>,
    mut commands: Commands,
) {
    let modes: HashMap<String, ComboboxMode> = boxes
        .iter()
        .map(|entry| (entry.id.clone(), entry.mode))
        .collect();
    let mut selected_state: HashMap<Entity, bool> = options
        .iter()
        .map(|item| (item.entity, item.selected))
        .collect();
    let initial_state = selected_state.clone();

    for request in requests.read() {
        let mode = modes
            .get(&request.id)
            .copied()
            .unwrap_or(ComboboxMode::Single);
        let Some(target) = options.iter().find(|item| {
            item.option.combobox_id == request.id && item.option.value == request.value
        }) else {
            continue;
        };
        if target.disabled {
            continue;
        }
        let target_entity = target.entity;
        match mode {
            ComboboxMode::Single => {
                for item in &options {
                    if item.option.combobox_id == request.id {
                        selected_state.insert(item.entity, item.entity == target_entity);
                    }
                }
                for mut entry in &mut boxes {
                    if entry.id == request.id {
                        entry.open = false;
                        entry.query.clear();
                        entry.highlighted = None;
                    }
                }
            }
            ComboboxMode::Multiple => {
                let current = selected_state.get(&target_entity).copied().unwrap_or(false);
                selected_state.insert(target_entity, !current);
            }
        }
    }

    for (entity, desired) in selected_state {
        let was = initial_state.get(&entity).copied().unwrap_or(false);
        if desired && !was {
            commands.entity(entity).try_insert(ComboboxSelected);
        } else if !desired && was {
            commands.entity(entity).try_remove::<ComboboxSelected>();
        }
    }
}

fn clear_selection(
    mut requests: MessageReader<ComboboxClearSelectionRequest>,
    selected: Query<(Entity, &ComboboxOption), With<ComboboxSelected>>,
    mut commands: Commands,
) {
    for request in requests.read() {
        for (entity, opt) in &selected {
            if opt.combobox_id == request.id {
                commands.entity(entity).try_remove::<ComboboxSelected>();
            }
        }
    }
}

fn step_highlight(
    mut requests: MessageReader<ComboboxStepHighlightRequest>,
    mut boxes: Query<&mut ComboboxEntry>,
    options: Query<ComboboxOptionQuery>,
) {
    for request in requests.read() {
        for mut entry in &mut boxes {
            if entry.id != request.id {
                continue;
            }
            let needle = entry.query.trim().to_lowercase();
            let mut matching: Vec<(u32, Entity, String)> = options
                .iter()
                .filter_map(|item| {
                    if item.disabled || item.option.combobox_id != request.id {
                        return None;
                    }
                    if needle.is_empty() || item.option.label.to_lowercase().contains(&needle) {
                        Some((
                            item.order.map_or(u32::MAX, |value| value.0),
                            item.entity,
                            item.option.value.clone(),
                        ))
                    } else {
                        None
                    }
                })
                .collect();
            matching.sort_by_key(|(order, entity, _)| (*order, entity.index()));
            if matching.is_empty() {
                entry.highlighted = None;
                continue;
            }
            let current_idx = entry
                .highlighted
                .as_deref()
                .and_then(|val| matching.iter().position(|(_, _, item)| item == val));
            let next_idx = match request.direction {
                ComboboxStepDirection::First => 0,
                ComboboxStepDirection::Last => matching.len() - 1,
                ComboboxStepDirection::Next => {
                    current_idx.map_or(0, |idx| (idx + 1) % matching.len())
                }
                ComboboxStepDirection::Previous => current_idx.map_or(matching.len() - 1, |idx| {
                    if idx == 0 {
                        matching.len() - 1
                    } else {
                        idx - 1
                    }
                }),
            };
            entry.open = true;
            entry.highlighted = Some(matching[next_idx].2.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn combobox_filters_steps_and_supports_multi_selection() {
        let mut app = App::new();
        app.add_plugins(ComboboxPlugin);

        let box_entity = app
            .world_mut()
            .spawn(ComboboxEntry {
                id: "tags".into(),
                mode: ComboboxMode::Multiple,
                open: false,
                query: String::new(),
                highlighted: None,
            })
            .id();
        let rust = app
            .world_mut()
            .spawn((
                ComboboxOption {
                    combobox_id: "tags".into(),
                    value: "rust".into(),
                    label: "Rust".into(),
                },
                Order(0),
            ))
            .id();
        let ruby = app
            .world_mut()
            .spawn((
                ComboboxOption {
                    combobox_id: "tags".into(),
                    value: "ruby".into(),
                    label: "Ruby".into(),
                },
                Order(1),
            ))
            .id();
        let _go = app
            .world_mut()
            .spawn((
                ComboboxOption {
                    combobox_id: "tags".into(),
                    value: "go".into(),
                    label: "Go".into(),
                },
                Order(2),
            ))
            .id();

        app.world_mut().write_message(ComboboxSetQueryRequest {
            id: "tags".into(),
            query: "ru".into(),
        });
        app.update();
        assert_eq!(
            app.world()
                .get::<ComboboxEntry>(box_entity)
                .unwrap()
                .highlighted
                .as_deref(),
            Some("rust")
        );

        app.world_mut().write_message(ComboboxStepHighlightRequest {
            id: "tags".into(),
            direction: ComboboxStepDirection::Next,
        });
        app.world_mut().write_message(ComboboxToggleSelectRequest {
            id: "tags".into(),
            value: "rust".into(),
        });
        app.world_mut().write_message(ComboboxToggleSelectRequest {
            id: "tags".into(),
            value: "ruby".into(),
        });
        app.update();
        assert_eq!(
            app.world()
                .get::<ComboboxEntry>(box_entity)
                .unwrap()
                .highlighted
                .as_deref(),
            Some("ruby")
        );
        assert!(app.world().get::<ComboboxSelected>(rust).is_some());
        assert!(app.world().get::<ComboboxSelected>(ruby).is_some());
    }
}
