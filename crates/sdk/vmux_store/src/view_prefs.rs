use std::collections::{BTreeMap, BTreeSet};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};

use crate::document::{DocumentPlugin, DocumentStoreSet};

const MIN_SPLIT_RATIO: f32 = 0.05;
const MAX_SPLIT_RATIO: f32 = 0.95;

#[vmux_macro::system_set]
pub struct PageViewPrefsSet;

pub struct PageViewPrefsPlugin;

impl Plugin for PageViewPrefsPlugin {
    fn is_unique(&self) -> bool {
        false
    }

    fn build(&self, app: &mut App) {
        if app.world().contains_resource::<PageViewPrefsInstalled>() {
            return;
        }
        app.insert_resource(PageViewPrefsInstalled)
            .add_plugins(DocumentPlugin::<PageViewPrefs>::default())
            .add_message::<SetSortOrder>()
            .add_message::<SetViewDensity>()
            .add_message::<ToggleColumnVisibility>()
            .add_message::<SetSplitRatio>()
            .add_message::<SetViewFilter>()
            .add_message::<ResetViewPrefs>()
            .add_message::<PageViewPrefsChanged>()
            .add_systems(
                Update,
                (
                    set_sort_order.run_if(on_message::<SetSortOrder>),
                    set_density.run_if(on_message::<SetViewDensity>),
                    toggle_column_visibility.run_if(on_message::<ToggleColumnVisibility>),
                    set_split_ratio.run_if(on_message::<SetSplitRatio>),
                    set_filter.run_if(on_message::<SetViewFilter>),
                    reset.run_if(on_message::<ResetViewPrefs>),
                )
                    .chain()
                    .in_set(PageViewPrefsSet)
                    .after(DocumentStoreSet::Sync),
            );
    }
}

#[derive(Resource)]
struct PageViewPrefsInstalled;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ViewDensity {
    Compact,
    #[default]
    Comfortable,
    Spacious,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ViewPreference {
    pub sort_field: Option<String>,
    pub sort_descending: bool,
    pub density: ViewDensity,
    pub hidden_columns: BTreeSet<String>,
    pub split_ratio: Option<f32>,
    pub active_filter: Option<String>,
}

#[derive(Component, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PageViewPrefs {
    pub views: BTreeMap<String, ViewPreference>,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct SetSortOrder {
    pub view_id: String,
    pub field: Option<String>,
    pub descending: bool,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct SetViewDensity {
    pub view_id: String,
    pub density: ViewDensity,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct ToggleColumnVisibility {
    pub view_id: String,
    pub column: String,
    pub visible: Option<bool>,
}

#[derive(Message, Clone, Debug, PartialEq)]
pub struct SetSplitRatio {
    pub view_id: String,
    pub ratio: Option<f32>,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct SetViewFilter {
    pub view_id: String,
    pub filter: Option<String>,
}

#[derive(Message, Clone, Debug, Default, PartialEq, Eq)]
pub struct ResetViewPrefs {
    pub view_id: Option<String>,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct PageViewPrefsChanged {
    pub view_id: Option<String>,
}

fn set_sort_order(
    mut requests: MessageReader<SetSortOrder>,
    mut prefs_query: Query<&mut PageViewPrefs>,
    mut changed: MessageWriter<PageViewPrefsChanged>,
) {
    let Ok(mut prefs) = prefs_query.single_mut() else {
        return;
    };
    for request in requests.read() {
        let normalized_field = request
            .field
            .as_deref()
            .map(str::trim)
            .filter(|field| !field.is_empty())
            .map(str::to_string);
        let unchanged = prefs.views.get(&request.view_id).is_some_and(|existing| {
            existing.sort_field == normalized_field
                && existing.sort_descending == request.descending
        });
        if unchanged {
            continue;
        }
        let entry = prefs.views.entry(request.view_id.clone()).or_default();
        entry.sort_field = normalized_field;
        entry.sort_descending = request.descending;
        changed.write(PageViewPrefsChanged {
            view_id: Some(request.view_id.clone()),
        });
    }
}

fn set_density(
    mut requests: MessageReader<SetViewDensity>,
    mut prefs_query: Query<&mut PageViewPrefs>,
    mut changed: MessageWriter<PageViewPrefsChanged>,
) {
    let Ok(mut prefs) = prefs_query.single_mut() else {
        return;
    };
    for request in requests.read() {
        let unchanged = prefs
            .views
            .get(&request.view_id)
            .is_some_and(|existing| existing.density == request.density);
        if unchanged {
            continue;
        }
        let entry = prefs.views.entry(request.view_id.clone()).or_default();
        entry.density = request.density;
        changed.write(PageViewPrefsChanged {
            view_id: Some(request.view_id.clone()),
        });
    }
}

fn toggle_column_visibility(
    mut requests: MessageReader<ToggleColumnVisibility>,
    mut prefs_query: Query<&mut PageViewPrefs>,
    mut changed: MessageWriter<PageViewPrefsChanged>,
) {
    let Ok(mut prefs) = prefs_query.single_mut() else {
        return;
    };
    for request in requests.read() {
        let column = request.column.trim();
        if column.is_empty() {
            continue;
        }
        let currently_hidden = prefs
            .views
            .get(&request.view_id)
            .is_some_and(|existing| existing.hidden_columns.contains(column));
        let should_hide = match request.visible {
            Some(true) => false,
            Some(false) => true,
            None => !currently_hidden,
        };
        if currently_hidden == should_hide {
            continue;
        }
        let entry = prefs.views.entry(request.view_id.clone()).or_default();
        if should_hide {
            entry.hidden_columns.insert(column.to_string());
        } else {
            entry.hidden_columns.remove(column);
        }
        changed.write(PageViewPrefsChanged {
            view_id: Some(request.view_id.clone()),
        });
    }
}

fn set_split_ratio(
    mut requests: MessageReader<SetSplitRatio>,
    mut prefs_query: Query<&mut PageViewPrefs>,
    mut changed: MessageWriter<PageViewPrefsChanged>,
) {
    let Ok(mut prefs) = prefs_query.single_mut() else {
        return;
    };
    for request in requests.read() {
        let clamped = match request.ratio {
            Some(value) if value.is_finite() => Some(value.clamp(MIN_SPLIT_RATIO, MAX_SPLIT_RATIO)),
            Some(_) => continue,
            None => None,
        };
        let unchanged = prefs
            .views
            .get(&request.view_id)
            .is_some_and(|existing| existing.split_ratio == clamped);
        if unchanged {
            continue;
        }
        let entry = prefs.views.entry(request.view_id.clone()).or_default();
        entry.split_ratio = clamped;
        changed.write(PageViewPrefsChanged {
            view_id: Some(request.view_id.clone()),
        });
    }
}

fn set_filter(
    mut requests: MessageReader<SetViewFilter>,
    mut prefs_query: Query<&mut PageViewPrefs>,
    mut changed: MessageWriter<PageViewPrefsChanged>,
) {
    let Ok(mut prefs) = prefs_query.single_mut() else {
        return;
    };
    for request in requests.read() {
        let normalized = request
            .filter
            .as_deref()
            .map(str::trim)
            .filter(|filter| !filter.is_empty())
            .map(str::to_string);
        let unchanged = prefs
            .views
            .get(&request.view_id)
            .is_some_and(|existing| existing.active_filter == normalized);
        if unchanged {
            continue;
        }
        let entry = prefs.views.entry(request.view_id.clone()).or_default();
        entry.active_filter = normalized;
        changed.write(PageViewPrefsChanged {
            view_id: Some(request.view_id.clone()),
        });
    }
}

fn reset(
    mut requests: MessageReader<ResetViewPrefs>,
    mut prefs_query: Query<&mut PageViewPrefs>,
    mut changed: MessageWriter<PageViewPrefsChanged>,
) {
    let Ok(mut prefs) = prefs_query.single_mut() else {
        return;
    };
    for request in requests.read() {
        match request.view_id.as_ref() {
            Some(view_id) => {
                if prefs.views.remove(view_id).is_some() {
                    changed.write(PageViewPrefsChanged {
                        view_id: Some(view_id.clone()),
                    });
                }
            }
            None => {
                if !prefs.views.is_empty() {
                    prefs.views.clear();
                    changed.write(PageViewPrefsChanged { view_id: None });
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::{
        DocumentFlushRequest, DocumentStoreConfig, DocumentStorePhase, DocumentStoreState,
    };
    use tempfile::TempDir;
    use web_time::Duration;

    fn prefs_app(path: std::path::PathBuf) -> App {
        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            PageViewPrefsPlugin,
            PageViewPrefsPlugin,
        ));
        let world = app.world_mut();
        *world
            .query::<&mut DocumentStoreConfig<PageViewPrefs>>()
            .single_mut(world)
            .unwrap() = DocumentStoreConfig::<PageViewPrefs> {
            path: Some(path),
            debounce: Duration::from_millis(50),
            periodic: None,
            ..Default::default()
        };
        app
    }

    fn doc_state(world: &World) -> &DocumentStoreState<PageViewPrefs> {
        world
            .iter_entities()
            .find_map(|entity| entity.get::<DocumentStoreState<PageViewPrefs>>())
            .expect("DocumentStoreState<PageViewPrefs>")
    }

    fn prefs(world: &World) -> &PageViewPrefs {
        world
            .iter_entities()
            .find_map(|entity| entity.get::<PageViewPrefs>())
            .expect("PageViewPrefs")
    }

    fn pump_until(app: &mut App, predicate: impl Fn(&World) -> bool) {
        for _ in 0..200 {
            app.update();
            if predicate(app.world()) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("timed out waiting for document store condition");
    }

    #[test]
    fn mutates_marks_dirty_and_round_trips_through_document_store() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("view-prefs.ron");

        let mut app = prefs_app(path.clone());
        pump_until(&mut app, |world| {
            doc_state(world).phase == DocumentStorePhase::Ready
        });

        app.world_mut().write_message(SetSortOrder {
            view_id: "tasks".into(),
            field: Some("priority".into()),
            descending: true,
        });
        app.world_mut().write_message(SetViewDensity {
            view_id: "tasks".into(),
            density: ViewDensity::Compact,
        });
        app.world_mut().write_message(ToggleColumnVisibility {
            view_id: "tasks".into(),
            column: "cycle".into(),
            visible: None,
        });
        app.world_mut().write_message(SetSplitRatio {
            view_id: "tasks".into(),
            ratio: Some(1.5),
        });
        app.world_mut().write_message(SetViewFilter {
            view_id: "tasks".into(),
            filter: Some("  Sprint 5  ".into()),
        });
        app.update();

        assert!(doc_state(app.world()).dirty);
        let view = &prefs(app.world()).views["tasks"];
        assert_eq!(view.sort_field.as_deref(), Some("priority"));
        assert!(view.sort_descending);
        assert_eq!(view.density, ViewDensity::Compact);
        assert!(view.hidden_columns.contains("cycle"));
        assert_eq!(view.split_ratio, Some(MAX_SPLIT_RATIO));
        assert_eq!(view.active_filter.as_deref(), Some("Sprint 5"));

        app.world_mut()
            .write_message(DocumentFlushRequest::<PageViewPrefs>::default());
        pump_until(&mut app, |world| {
            let state = doc_state(world);
            !state.saving && !state.dirty && state.saved_revision > 0
        });
        assert!(path.exists());

        let mut reloaded = prefs_app(path);
        pump_until(&mut reloaded, |world| {
            doc_state(world).phase == DocumentStorePhase::Ready
        });

        let restored = &prefs(reloaded.world()).views["tasks"];
        assert_eq!(restored.sort_field.as_deref(), Some("priority"));
        assert!(restored.sort_descending);
        assert_eq!(restored.density, ViewDensity::Compact);
        assert!(restored.hidden_columns.contains("cycle"));
        assert_eq!(restored.split_ratio, Some(MAX_SPLIT_RATIO));
        assert_eq!(restored.active_filter.as_deref(), Some("Sprint 5"));

        reloaded.world_mut().write_message(ToggleColumnVisibility {
            view_id: "tasks".into(),
            column: "cycle".into(),
            visible: Some(true),
        });
        reloaded.world_mut().write_message(SetSplitRatio {
            view_id: "tasks".into(),
            ratio: Some(f32::NAN),
        });
        reloaded.world_mut().write_message(SetViewFilter {
            view_id: "tasks".into(),
            filter: Some("   ".into()),
        });
        reloaded.update();

        let updated = &prefs(reloaded.world()).views["tasks"];
        assert!(!updated.hidden_columns.contains("cycle"));
        assert_eq!(updated.split_ratio, Some(MAX_SPLIT_RATIO));
        assert_eq!(updated.active_filter, None);

        reloaded.world_mut().write_message(ResetViewPrefs {
            view_id: Some("tasks".into()),
        });
        reloaded.update();
        assert!(prefs(reloaded.world()).views.is_empty());
    }
}
