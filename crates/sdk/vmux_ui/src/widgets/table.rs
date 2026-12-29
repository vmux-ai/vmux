use std::collections::{HashMap, HashSet};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;

use vmux_ecs::Order;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum TablePhase {
    Query,
    Selection,
}

pub struct TablePlugin;

impl Plugin for TablePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<TableToggleSortRequest>()
            .add_message::<TableSetFilterRequest>()
            .add_message::<TableToggleSelectRowRequest>()
            .add_message::<TableSelectAllRequest>()
            .add_message::<TableClearSelectionRequest>()
            .add_message::<TableStepActiveRowRequest>()
            .configure_sets(Update, TableSet::Apply)
            .configure_sets(
                Update,
                (TablePhase::Query, TablePhase::Selection)
                    .chain()
                    .in_set(TableSet::Apply),
            )
            .add_systems(
                Update,
                (toggle_sort, set_filter).chain().in_set(TablePhase::Query),
            )
            .add_systems(
                Update,
                (
                    toggle_select_row,
                    select_all,
                    clear_selection,
                    step_active_row,
                )
                    .chain()
                    .in_set(TablePhase::Selection),
            );
    }
}

#[vmux_ecs::system_set]
pub enum TableSet {
    Apply,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TableSortDirection {
    #[default]
    Ascending,
    Descending,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TableRowStep {
    #[default]
    Next,
    Previous,
    First,
    Last,
}

#[derive(Component, Clone, Debug, PartialEq, Eq, Hash)]
pub struct TableStateEntry {
    pub id: String,
    pub filter: String,
    pub sort_column: Option<String>,
    pub sort_direction: TableSortDirection,
    pub active_row: Option<String>,
}

#[derive(Component, Clone, Debug, PartialEq, Eq, Hash)]
pub struct TableRowEntry {
    pub table_id: String,
    pub row_id: String,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TableRowSelected;

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct TableToggleSortRequest {
    pub table_id: String,
    pub column_id: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct TableSetFilterRequest {
    pub table_id: String,
    pub filter: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct TableToggleSelectRowRequest {
    pub table_id: String,
    pub row_id: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct TableSelectAllRequest {
    pub table_id: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct TableClearSelectionRequest {
    pub table_id: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct TableStepActiveRowRequest {
    pub table_id: String,
    pub step: TableRowStep,
}

fn toggle_sort(
    mut requests: MessageReader<TableToggleSortRequest>,
    mut tables: Query<&mut TableStateEntry>,
) {
    for request in requests.read() {
        for mut table in &mut tables {
            if table.id != request.table_id {
                continue;
            }
            if table.sort_column.as_deref() == Some(request.column_id.as_str()) {
                match table.sort_direction {
                    TableSortDirection::Ascending => {
                        table.sort_direction = TableSortDirection::Descending;
                    }
                    TableSortDirection::Descending => {
                        table.sort_column = None;
                        table.sort_direction = TableSortDirection::Ascending;
                    }
                }
            } else {
                table.sort_column = Some(request.column_id.clone());
                table.sort_direction = TableSortDirection::Ascending;
            }
        }
    }
}

fn set_filter(
    mut requests: MessageReader<TableSetFilterRequest>,
    mut tables: Query<&mut TableStateEntry>,
) {
    for request in requests.read() {
        for mut table in &mut tables {
            if table.id == request.table_id {
                table.filter = request.filter.clone();
            }
        }
    }
}

fn toggle_select_row(
    mut requests: MessageReader<TableToggleSelectRowRequest>,
    rows: Query<(Entity, &TableRowEntry, Has<TableRowSelected>)>,
    mut commands: Commands,
) {
    let mut changes: HashMap<Entity, (bool, bool)> = HashMap::new();
    for request in requests.read() {
        for (entity, row, selected) in &rows {
            if row.table_id == request.table_id && row.row_id == request.row_id {
                changes
                    .entry(entity)
                    .and_modify(|(_, desired)| *desired = !*desired)
                    .or_insert((selected, !selected));
            }
        }
    }
    for (entity, (was, desired)) in changes {
        if desired && !was {
            commands.entity(entity).try_insert(TableRowSelected);
        } else if !desired && was {
            commands.entity(entity).try_remove::<TableRowSelected>();
        }
    }
}

fn select_all(
    mut requests: MessageReader<TableSelectAllRequest>,
    rows: Query<(Entity, &TableRowEntry, Has<TableRowSelected>)>,
    mut commands: Commands,
) {
    let tables: HashSet<String> = requests.read().map(|req| req.table_id.clone()).collect();
    if tables.is_empty() {
        return;
    }
    for (entity, row, selected) in &rows {
        if tables.contains(&row.table_id) && !selected {
            commands.entity(entity).try_insert(TableRowSelected);
        }
    }
}

fn clear_selection(
    mut requests: MessageReader<TableClearSelectionRequest>,
    rows: Query<(Entity, &TableRowEntry), With<TableRowSelected>>,
    mut commands: Commands,
) {
    let tables: HashSet<String> = requests.read().map(|req| req.table_id.clone()).collect();
    if tables.is_empty() {
        return;
    }
    for (entity, row) in &rows {
        if tables.contains(&row.table_id) {
            commands.entity(entity).try_remove::<TableRowSelected>();
        }
    }
}

fn step_active_row(
    mut requests: MessageReader<TableStepActiveRowRequest>,
    mut tables: Query<&mut TableStateEntry>,
    rows: Query<(Entity, &TableRowEntry, Option<&Order>)>,
) {
    let mut by_table: HashMap<String, Vec<(u32, Entity, String)>> = HashMap::new();
    for (entity, row, order) in &rows {
        by_table.entry(row.table_id.clone()).or_default().push((
            order.map_or(u32::MAX, |value| value.0),
            entity,
            row.row_id.clone(),
        ));
    }
    for list in by_table.values_mut() {
        list.sort_by_key(|(order, entity, _)| (*order, entity.index()));
    }

    for request in requests.read() {
        let Some(list) = by_table.get(&request.table_id) else {
            continue;
        };
        if list.is_empty() {
            continue;
        }
        for mut table in &mut tables {
            if table.id != request.table_id {
                continue;
            }
            let current = table
                .active_row
                .as_deref()
                .and_then(|id| list.iter().position(|(_, _, row_id)| row_id == id));
            let next_idx = match request.step {
                TableRowStep::First => 0,
                TableRowStep::Last => list.len() - 1,
                TableRowStep::Next => current.map_or(0, |idx| (idx + 1).min(list.len() - 1)),
                TableRowStep::Previous => {
                    current.map_or(list.len() - 1, |idx| idx.saturating_sub(1))
                }
            };
            table.active_row = Some(list[next_idx].2.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_cycles_sort_selects_rows_and_steps_active_row() {
        let mut app = App::new();
        app.add_plugins(TablePlugin);

        let tbl = app
            .world_mut()
            .spawn(TableStateEntry {
                id: "services".into(),
                filter: String::new(),
                sort_column: None,
                sort_direction: TableSortDirection::Ascending,
                active_row: None,
            })
            .id();
        let r1 = app
            .world_mut()
            .spawn((
                TableRowEntry {
                    table_id: "services".into(),
                    row_id: "r1".into(),
                },
                Order(0),
            ))
            .id();
        let r2 = app
            .world_mut()
            .spawn((
                TableRowEntry {
                    table_id: "services".into(),
                    row_id: "r2".into(),
                },
                Order(1),
            ))
            .id();

        app.world_mut().write_message(TableToggleSortRequest {
            table_id: "services".into(),
            column_id: "p95".into(),
        });
        app.world_mut().write_message(TableStepActiveRowRequest {
            table_id: "services".into(),
            step: TableRowStep::Next,
        });
        app.world_mut().write_message(TableSelectAllRequest {
            table_id: "services".into(),
        });
        app.update();

        let state = app.world().get::<TableStateEntry>(tbl).unwrap();
        assert_eq!(state.sort_column.as_deref(), Some("p95"));
        assert_eq!(state.sort_direction, TableSortDirection::Ascending);
        assert_eq!(state.active_row.as_deref(), Some("r1"));
        assert!(app.world().get::<TableRowSelected>(r1).is_some());
        assert!(app.world().get::<TableRowSelected>(r2).is_some());
    }
}
