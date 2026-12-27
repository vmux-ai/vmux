use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};
use vmux_store::{
    RonDocument, RonDocumentDirty, RonDocumentPath, RonDocumentPlugin, RonDocumentSet,
};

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
        let world = app.world_mut();
        if world
            .query_filtered::<Entity, With<RonDocument<PageViewPrefs>>>()
            .iter(world)
            .next()
            .is_none()
        {
            world.spawn((
                Name::new("Page view prefs"),
                RonDocumentPath(PathBuf::new()),
                RonDocument::<PageViewPrefs>::default(),
            ));
        }
        app.insert_resource(PageViewPrefsInstalled)
            .add_plugins(RonDocumentPlugin::<PageViewPrefs>::default())
            .add_message::<SetViewFilter>()
            .add_systems(
                Update,
                set_filter
                    .run_if(on_message::<SetViewFilter>)
                    .in_set(PageViewPrefsSet)
                    .after(RonDocumentSet::Load),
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

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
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
    mut prefs_query: Query<(Entity, &mut RonDocument<PageViewPrefs>)>,
    mut commands: Commands,
) {
    let Ok((entity, mut prefs)) = prefs_query.single_mut() else {
        return;
    };
    let mut changed = false;
    for request in requests.read() {
        let normalized = request
            .filter
            .as_deref()
            .map(str::trim)
            .filter(|filter| !filter.is_empty())
            .map(str::to_string);
        let unchanged = prefs
            .0
            .views
            .get(&request.view_id)
            .is_some_and(|existing| existing.active_filter == normalized);
        if unchanged {
            continue;
        }
        let entry = prefs.0.views.entry(request.view_id.clone()).or_default();
        entry.active_filter = normalized;
        changed = true;
    }
    if changed {
        commands
            .entity(entity)
            .insert(RonDocumentDirty::<PageViewPrefs>::default());
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use vmux_store::RonDocumentStatus;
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
        app.add_plugins((PageViewPrefsPlugin, PageViewPrefsPlugin));
        let world = app.world_mut();
        world
            .query_filtered::<&mut RonDocumentPath, With<RonDocument<PageViewPrefs>>>()
            .single_mut(world)
            .unwrap()
            .0 = path;
        app
    }

    fn doc_status(world: &World) -> &RonDocumentStatus {
        world
            .iter_entities()
            .find_map(|entity| {
                entity
                    .contains::<RonDocument<PageViewPrefs>>()
                    .then(|| entity.get::<RonDocumentStatus>())
                    .flatten()
            })
            .expect("RonDocumentStatus")
    }

    fn prefs(world: &World) -> &PageViewPrefs {
        world
            .iter_entities()
            .find_map(|entity| entity.get::<RonDocument<PageViewPrefs>>())
            .map(|doc| &doc.0)
            .expect("RonDocument<PageViewPrefs>")
    }

    #[test]
    fn filter_mutation_and_v1_ron_round_trip_through_ron_document() {
        let dir = TestTempDir::new("vmux-tasks-view-prefs").unwrap();
        let path = dir.write_file("view-prefs.ron", VIEW_PREFS_V1_RON).unwrap();

        let mut app = prefs_app(path.clone());
        app.update();
        assert_eq!(
            *doc_status(app.world()),
            RonDocumentStatus::Loaded { existed: true }
        );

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
        assert_eq!(*doc_status(app.world()), RonDocumentStatus::Saved);

        let mut reloaded = prefs_app(path);
        reloaded.update();
        assert_eq!(
            *doc_status(reloaded.world()),
            RonDocumentStatus::Loaded { existed: true }
        );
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
