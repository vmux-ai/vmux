use std::any::TypeId;
use std::collections::HashSet;
use std::fmt;
use std::hash::Hash;
use std::marker::PhantomData;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::message::Messages;
use bevy_ecs::prelude::*;

#[vmux_ecs::system_set(typed)]
pub struct CollectionSelectionSet(TypeId);

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct SelectionItemPhase(TypeId);

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct SelectionBulkPhase(TypeId);

#[vmux_ecs::phantom_default]
pub struct CollectionSelectionPlugin<Id: Eq + Hash + Clone + Send + Sync + 'static = Entity>(
    PhantomData<fn() -> Id>,
);

impl<Id: Eq + Hash + Clone + Send + Sync + 'static> Plugin for CollectionSelectionPlugin<Id> {
    fn is_unique(&self) -> bool {
        false
    }

    fn build(&self, app: &mut App) {
        if app
            .world()
            .contains_resource::<Messages<SelectSingle<Id>>>()
        {
            return;
        }
        let set = CollectionSelectionSet::of::<Id>();
        let ty = TypeId::of::<Id>();
        app.add_message::<SelectSingle<Id>>()
            .add_message::<ToggleSelection<Id>>()
            .add_message::<SelectRange<Id>>()
            .add_message::<SelectAll<Id>>()
            .add_message::<ClearSelection<Id>>()
            .add_message::<PruneSelection<Id>>()
            .add_message::<SelectionChanged<Id>>()
            .configure_sets(
                Update,
                (SelectionItemPhase(ty), SelectionBulkPhase(ty))
                    .chain()
                    .in_set(set),
            )
            .add_systems(
                Update,
                (
                    apply_single::<Id>.run_if(on_message::<SelectSingle<Id>>),
                    toggle::<Id>.run_if(on_message::<ToggleSelection<Id>>),
                    apply_range::<Id>.run_if(on_message::<SelectRange<Id>>),
                )
                    .chain()
                    .in_set(SelectionItemPhase(ty)),
            )
            .add_systems(
                Update,
                (
                    apply_all::<Id>.run_if(on_message::<SelectAll<Id>>),
                    clear::<Id>.run_if(on_message::<ClearSelection<Id>>),
                    prune::<Id>.run_if(on_message::<PruneSelection<Id>>),
                )
                    .chain()
                    .in_set(SelectionBulkPhase(ty)),
            );
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SelectionMode {
    Single,
    #[default]
    Multiple,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct Selection<Id: Eq + Hash + Clone + Send + Sync + 'static = Entity> {
    pub mode: SelectionMode,
    pub selected: HashSet<Id>,
    pub anchor: Option<Id>,
    pub focus: Option<Id>,
}

impl<Id: Eq + Hash + Clone + Send + Sync + 'static> Default for Selection<Id> {
    fn default() -> Self {
        Self {
            mode: SelectionMode::Multiple,
            selected: HashSet::new(),
            anchor: None,
            focus: None,
        }
    }
}

impl<Id: Eq + Hash + Clone + Send + Sync + 'static> From<SelectionMode> for Selection<Id> {
    fn from(mode: SelectionMode) -> Self {
        Self {
            mode,
            ..Self::default()
        }
    }
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct SelectSingle<Id: Eq + Hash + Clone + Send + Sync + 'static> {
    pub target: Entity,
    pub id: Id,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct ToggleSelection<Id: Eq + Hash + Clone + Send + Sync + 'static> {
    pub target: Entity,
    pub id: Id,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct SelectRange<Id: Eq + Hash + Clone + Send + Sync + 'static> {
    pub target: Entity,
    pub anchor: Option<Id>,
    pub end: Id,
    pub ordered_ids: Vec<Id>,
    pub extend: bool,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct SelectAll<Id: Eq + Hash + Clone + Send + Sync + 'static> {
    pub target: Entity,
    pub ordered_ids: Vec<Id>,
}

#[derive(Message)]
pub struct ClearSelection<Id: Eq + Hash + Clone + Send + Sync + 'static> {
    pub target: Entity,
    pub marker: PhantomData<fn() -> Id>,
}

impl<Id: Eq + Hash + Clone + Send + Sync + 'static> From<Entity> for ClearSelection<Id> {
    fn from(target: Entity) -> Self {
        Self {
            target,
            marker: PhantomData,
        }
    }
}

impl<Id: Eq + Hash + Clone + Send + Sync + 'static> Clone for ClearSelection<Id> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<Id: Eq + Hash + Clone + Send + Sync + 'static> Copy for ClearSelection<Id> {}

impl<Id: Eq + Hash + Clone + Send + Sync + 'static> PartialEq for ClearSelection<Id> {
    fn eq(&self, other: &Self) -> bool {
        self.target == other.target
    }
}

impl<Id: Eq + Hash + Clone + Send + Sync + 'static> Eq for ClearSelection<Id> {}

impl<Id: Eq + Hash + Clone + Send + Sync + 'static> fmt::Debug for ClearSelection<Id> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ClearSelection")
            .field("target", &self.target)
            .finish()
    }
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct PruneSelection<Id: Eq + Hash + Clone + Send + Sync + 'static> {
    pub target: Entity,
    pub valid_ids: HashSet<Id>,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct SelectionChanged<Id: Eq + Hash + Clone + Send + Sync + 'static> {
    pub target: Entity,
    pub count: usize,
    pub focus: Option<Id>,
}

fn apply_single<Id: Eq + Hash + Clone + Send + Sync + 'static>(
    mut requests: MessageReader<SelectSingle<Id>>,
    mut selections: Query<&mut Selection<Id>>,
    mut changed: MessageWriter<SelectionChanged<Id>>,
) {
    for request in requests.read() {
        let Ok(mut selection) = selections.get_mut(request.target) else {
            continue;
        };
        if selection.selected.len() == 1
            && selection.selected.contains(&request.id)
            && selection.anchor.as_ref() == Some(&request.id)
            && selection.focus.as_ref() == Some(&request.id)
        {
            continue;
        }
        selection.selected.clear();
        selection.selected.insert(request.id.clone());
        selection.anchor = Some(request.id.clone());
        selection.focus = Some(request.id.clone());
        changed.write(SelectionChanged {
            target: request.target,
            count: selection.selected.len(),
            focus: selection.focus.clone(),
        });
    }
}

fn toggle<Id: Eq + Hash + Clone + Send + Sync + 'static>(
    mut requests: MessageReader<ToggleSelection<Id>>,
    mut selections: Query<&mut Selection<Id>>,
    mut changed: MessageWriter<SelectionChanged<Id>>,
) {
    for request in requests.read() {
        let Ok(mut selection) = selections.get_mut(request.target) else {
            continue;
        };
        if selection.selected.contains(&request.id) {
            selection.selected.remove(&request.id);
            if selection.anchor.as_ref() == Some(&request.id) {
                selection.anchor = None;
            }
            selection.focus = if selection.selected.is_empty() {
                None
            } else {
                Some(request.id.clone())
            };
        } else {
            if selection.mode == SelectionMode::Single {
                selection.selected.clear();
            }
            selection.selected.insert(request.id.clone());
            selection.anchor = Some(request.id.clone());
            selection.focus = Some(request.id.clone());
        }
        changed.write(SelectionChanged {
            target: request.target,
            count: selection.selected.len(),
            focus: selection.focus.clone(),
        });
    }
}

fn apply_range<Id: Eq + Hash + Clone + Send + Sync + 'static>(
    mut requests: MessageReader<SelectRange<Id>>,
    mut selections: Query<&mut Selection<Id>>,
    mut changed: MessageWriter<SelectionChanged<Id>>,
) {
    for request in requests.read() {
        let Ok(mut selection) = selections.get_mut(request.target) else {
            continue;
        };
        let Some(end_index) = request.ordered_ids.iter().position(|id| id == &request.end) else {
            continue;
        };
        if selection.mode == SelectionMode::Single {
            selection.selected.clear();
            selection.selected.insert(request.end.clone());
            selection.anchor = Some(request.end.clone());
            selection.focus = Some(request.end.clone());
            changed.write(SelectionChanged {
                target: request.target,
                count: 1,
                focus: selection.focus.clone(),
            });
            continue;
        }
        let anchor_id = request
            .anchor
            .as_ref()
            .or(selection.anchor.as_ref())
            .unwrap_or(&request.end);
        let start_index = request
            .ordered_ids
            .iter()
            .position(|id| id == anchor_id)
            .unwrap_or(end_index);
        let (low, high) = if start_index <= end_index {
            (start_index, end_index)
        } else {
            (end_index, start_index)
        };
        if !request.extend {
            selection.selected.clear();
        }
        for id in &request.ordered_ids[low..=high] {
            selection.selected.insert(id.clone());
        }
        if selection.anchor.is_none() || request.anchor.is_some() {
            selection.anchor = Some(request.ordered_ids[start_index].clone());
        }
        selection.focus = Some(request.end.clone());
        changed.write(SelectionChanged {
            target: request.target,
            count: selection.selected.len(),
            focus: selection.focus.clone(),
        });
    }
}

fn apply_all<Id: Eq + Hash + Clone + Send + Sync + 'static>(
    mut requests: MessageReader<SelectAll<Id>>,
    mut selections: Query<&mut Selection<Id>>,
    mut changed: MessageWriter<SelectionChanged<Id>>,
) {
    for request in requests.read() {
        let Ok(mut selection) = selections.get_mut(request.target) else {
            continue;
        };
        selection.selected.clear();
        if selection.mode == SelectionMode::Single {
            if let Some(first) = request.ordered_ids.first() {
                selection.selected.insert(first.clone());
                selection.anchor = Some(first.clone());
                selection.focus = Some(first.clone());
            } else {
                selection.anchor = None;
                selection.focus = None;
            }
        } else {
            for id in &request.ordered_ids {
                selection.selected.insert(id.clone());
            }
            selection.anchor = request.ordered_ids.first().cloned();
            selection.focus = request.ordered_ids.last().cloned();
        }
        changed.write(SelectionChanged {
            target: request.target,
            count: selection.selected.len(),
            focus: selection.focus.clone(),
        });
    }
}

fn clear<Id: Eq + Hash + Clone + Send + Sync + 'static>(
    mut requests: MessageReader<ClearSelection<Id>>,
    mut selections: Query<&mut Selection<Id>>,
    mut changed: MessageWriter<SelectionChanged<Id>>,
) {
    for request in requests.read() {
        let Ok(mut selection) = selections.get_mut(request.target) else {
            continue;
        };
        if selection.selected.is_empty() && selection.anchor.is_none() && selection.focus.is_none()
        {
            continue;
        }
        selection.selected.clear();
        selection.anchor = None;
        selection.focus = None;
        changed.write(SelectionChanged {
            target: request.target,
            count: 0,
            focus: None,
        });
    }
}

fn prune<Id: Eq + Hash + Clone + Send + Sync + 'static>(
    mut requests: MessageReader<PruneSelection<Id>>,
    mut selections: Query<&mut Selection<Id>>,
    mut changed: MessageWriter<SelectionChanged<Id>>,
) {
    for request in requests.read() {
        let Ok(mut selection) = selections.get_mut(request.target) else {
            continue;
        };
        let before = selection.selected.len();
        selection
            .selected
            .retain(|id| request.valid_ids.contains(id));
        let mut mutated = selection.selected.len() != before;
        if selection
            .anchor
            .as_ref()
            .is_some_and(|id| !request.valid_ids.contains(id))
        {
            selection.anchor = None;
            mutated = true;
        }
        if selection
            .focus
            .as_ref()
            .is_some_and(|id| !request.valid_ids.contains(id))
        {
            selection.focus = None;
            mutated = true;
        }
        if mutated {
            changed.write(SelectionChanged {
                target: request.target,
                count: selection.selected.len(),
                focus: selection.focus.clone(),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ordered() -> Vec<String> {
        ["a", "b", "c", "d", "e"]
            .into_iter()
            .map(String::from)
            .collect()
    }

    #[test]
    fn multiple_mode_handles_single_toggle_range_all_prune_and_clear_transitions() {
        let mut app = App::new();
        app.add_plugins((
            CollectionSelectionPlugin::<String>::default(),
            CollectionSelectionPlugin::<String>::default(),
        ));
        let view = app.world_mut().spawn(Selection::<String>::default()).id();
        let other = app.world_mut().spawn(Selection::<String>::default()).id();

        app.world_mut().write_message(SelectSingle {
            target: view,
            id: "b".to_string(),
        });
        app.update();
        let state = app.world().get::<Selection<String>>(view).unwrap();
        assert_eq!(state.selected, HashSet::from(["b".to_string()]));
        assert_eq!(state.anchor.as_deref(), Some("b"));
        assert_eq!(state.focus.as_deref(), Some("b"));
        assert!(
            app.world()
                .get::<Selection<String>>(other)
                .unwrap()
                .selected
                .is_empty()
        );

        app.world_mut().write_message(SelectRange {
            target: view,
            anchor: None,
            end: "d".into(),
            ordered_ids: ordered(),
            extend: false,
        });
        app.update();
        let state = app.world().get::<Selection<String>>(view).unwrap();
        assert_eq!(
            state.selected,
            HashSet::from(["b".to_string(), "c".to_string(), "d".to_string()])
        );
        assert_eq!(state.anchor.as_deref(), Some("b"));
        assert_eq!(state.focus.as_deref(), Some("d"));

        app.world_mut().write_message(ToggleSelection {
            target: view,
            id: "b".to_string(),
        });
        app.update();
        let state = app.world().get::<Selection<String>>(view).unwrap();
        assert!(!state.selected.contains("b"));
        assert_eq!(state.selected.len(), 2);

        app.world_mut().write_message(SelectAll {
            target: view,
            ordered_ids: ordered(),
        });
        app.update();
        let state = app.world().get::<Selection<String>>(view).unwrap();
        assert_eq!(state.selected.len(), 5);
        assert_eq!(state.anchor.as_deref(), Some("a"));
        assert_eq!(state.focus.as_deref(), Some("e"));

        app.world_mut().write_message(PruneSelection {
            target: view,
            valid_ids: HashSet::from(["b".to_string(), "c".to_string()]),
        });
        app.update();
        let state = app.world().get::<Selection<String>>(view).unwrap();
        assert_eq!(
            state.selected,
            HashSet::from(["b".to_string(), "c".to_string()])
        );
        assert_eq!(state.anchor, None);
        assert_eq!(state.focus, None);

        app.world_mut()
            .write_message(ClearSelection::<String>::from(view));
        app.update();
        let state = app.world().get::<Selection<String>>(view).unwrap();
        assert!(state.selected.is_empty());
        assert_eq!(state.anchor, None);
        assert_eq!(state.focus, None);

        let events: Vec<_> = app
            .world_mut()
            .resource_mut::<Messages<SelectionChanged<String>>>()
            .drain()
            .collect();
        assert_eq!(events.last().map(|event| event.count), Some(0));
    }

    #[test]
    fn single_mode_enforces_at_most_one_selected_item_across_all_requests() {
        let mut app = App::new();
        app.add_plugins(CollectionSelectionPlugin::<String>::default());
        let view = app
            .world_mut()
            .spawn(Selection::<String>::from(SelectionMode::Single))
            .id();

        app.world_mut().write_message(ToggleSelection {
            target: view,
            id: "a".to_string(),
        });
        app.update();
        assert_eq!(
            app.world().get::<Selection<String>>(view).unwrap().selected,
            HashSet::from(["a".to_string()])
        );

        app.world_mut().write_message(ToggleSelection {
            target: view,
            id: "c".to_string(),
        });
        app.update();
        let state = app.world().get::<Selection<String>>(view).unwrap();
        assert_eq!(state.selected, HashSet::from(["c".to_string()]));
        assert_eq!(state.anchor.as_deref(), Some("c"));
        assert_eq!(state.focus.as_deref(), Some("c"));

        app.world_mut().write_message(SelectRange {
            target: view,
            anchor: Some("a".into()),
            end: "e".into(),
            ordered_ids: ordered(),
            extend: true,
        });
        app.update();
        assert_eq!(
            app.world().get::<Selection<String>>(view).unwrap().selected,
            HashSet::from(["e".to_string()])
        );

        app.world_mut().write_message(SelectAll {
            target: view,
            ordered_ids: ordered(),
        });
        app.update();
        assert_eq!(
            app.world().get::<Selection<String>>(view).unwrap().selected,
            HashSet::from(["a".to_string()])
        );

        app.world_mut().write_message(ToggleSelection {
            target: view,
            id: "a".to_string(),
        });
        app.update();
        assert!(
            app.world()
                .get::<Selection<String>>(view)
                .unwrap()
                .selected
                .is_empty()
        );
    }
}
