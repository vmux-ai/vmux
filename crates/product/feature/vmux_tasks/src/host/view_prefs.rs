use std::collections::{BTreeMap, BTreeSet};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};
use vmux_store::{DocumentPlugin, DocumentStoreSet};

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct PageViewPrefsSet;

pub(super) struct PageViewPrefsPlugin;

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
            .add_message::<SetViewFilter>()
            .add_systems(
                Update,
                set_filter
                    .run_if(on_message::<SetViewFilter>)
                    .in_set(PageViewPrefsSet)
                    .after(DocumentStoreSet::Sync),
            );
    }
}

#[derive(Resource)]
struct PageViewPrefsInstalled;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(super) enum ViewDensity {
    Compact,
    #[default]
    Comfortable,
    Spacious,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(super) struct ViewPreference {
    pub(super) sort_field: Option<String>,
    pub(super) sort_descending: bool,
    pub(super) density: ViewDensity,
    pub(super) hidden_columns: BTreeSet<String>,
    pub(super) split_ratio: Option<f32>,
    pub(super) active_filter: Option<String>,
}

#[derive(Component, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(super) struct PageViewPrefs {
    pub(super) views: BTreeMap<String, ViewPreference>,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub(super) struct SetViewFilter {
    pub(super) view_id: String,
    pub(super) filter: Option<String>,
}

fn set_filter(
    mut requests: MessageReader<SetViewFilter>,
    mut prefs_query: Query<&mut PageViewPrefs>,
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
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::thread;
    use std::time::Duration;

    use vmux_store::{
        DocumentFlushRequest, DocumentFormat, DocumentStoreConfig, DocumentStorePhase,
        DocumentStoreState,
    };
    use vmux_test::TestTempDir;

    use super::*;

    const VIEW_PREFS_V1_RON: &str = r#"(
    views: {
        "knowledge": (
            sort_field: Some("updated_at"),
            sort_descending: true,
            density: Spacious,
            hidden_columns: [
                "archive_reason",
            ],
            split_ratio: Some(0.35),
            active_filter: Some("tag:architecture"),
        ),
        "tasks": (
            sort_field: Some("priority"),
            sort_descending: false,
            density: Compact,
            hidden_columns: [
                "cycle",
                "estimate",
            ],
            split_ratio: Some(0.5),
            active_filter: None,
        ),
    },
)
"#;

    fn prefs_app(path: PathBuf) -> App {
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
            format: DocumentFormat::Ron,
            debounce: Duration::ZERO,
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
            thread::sleep(Duration::from_millis(5));
        }
        panic!("timed out waiting for document store condition");
    }

    #[test]
    fn filter_mutation_and_v1_ron_round_trip_through_document_store() {
        let dir = TestTempDir::new("vmux-tasks-view-prefs").unwrap();
        let path = dir.write_file("view-prefs.ron", VIEW_PREFS_V1_RON).unwrap();

        let mut app = prefs_app(path.clone());
        pump_until(&mut app, |world| {
            doc_state(world).phase == DocumentStorePhase::Ready
        });

        let expected = PageViewPrefs {
            views: BTreeMap::from([
                (
                    "knowledge".into(),
                    ViewPreference {
                        sort_field: Some("updated_at".into()),
                        sort_descending: true,
                        density: ViewDensity::Spacious,
                        hidden_columns: BTreeSet::from(["archive_reason".into()]),
                        split_ratio: Some(0.35),
                        active_filter: Some("tag:architecture".into()),
                    },
                ),
                (
                    "tasks".into(),
                    ViewPreference {
                        sort_field: Some("priority".into()),
                        sort_descending: false,
                        density: ViewDensity::Compact,
                        hidden_columns: BTreeSet::from(["cycle".into(), "estimate".into()]),
                        split_ratio: Some(0.5),
                        active_filter: None,
                    },
                ),
            ]),
        };
        assert_eq!(*prefs(app.world()), expected);

        app.world_mut().write_message(SetViewFilter {
            view_id: "tasks".into(),
            filter: Some("  Sprint 5  ".into()),
        });
        app.update();
        assert_eq!(
            prefs(app.world()).views["tasks"].active_filter.as_deref(),
            Some("Sprint 5")
        );

        app.world_mut()
            .write_message(DocumentFlushRequest::<PageViewPrefs>::default());
        pump_until(&mut app, |world| {
            let state = doc_state(world);
            !state.saving && !state.dirty && state.saved_revision > 0
        });

        let mut reloaded = prefs_app(path);
        pump_until(&mut reloaded, |world| {
            doc_state(world).phase == DocumentStorePhase::Ready
        });
        assert_eq!(
            prefs(reloaded.world()).views["tasks"]
                .active_filter
                .as_deref(),
            Some("Sprint 5")
        );

        reloaded.world_mut().write_message(SetViewFilter {
            view_id: "tasks".into(),
            filter: Some("   ".into()),
        });
        reloaded.update();
        assert_eq!(prefs(reloaded.world()).views["tasks"].active_filter, None);
    }
}
