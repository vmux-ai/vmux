use super::*;
use crate::host::edit::{EditMode, highlight_cache::HighlightCache};
use crate::host::fold::{FoldRegion, FoldState};
use crate::host::fold_filesystem::FileStore;
use crate::host::fold_preferences::{LoadRequest, Snapshot};
use bevy_app::Plugin as BevyPlugin;
use bevy_app::prelude::App;
use bevy_ecs::prelude::{Commands, Component, Entity, Query, World};

struct Fixture {
    app: App,
    ticket: Ticket,
    views: Vec<Entity>,
    directory: tempfile::TempDir,
}

#[derive(Component)]
struct PendingEditor(Entity);

struct MaterializationPlugin;

impl BevyPlugin for MaterializationPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            materialize
                .after(FoldSet::Restore)
                .in_set(EditorFileLoadedSet),
        );
    }
}

fn materialize(pending: Query<(Entity, &PendingEditor)>, mut commands: Commands) {
    for (entity, pending) in &pending {
        let source = pending.0;
        commands.queue(move |world: &mut World| {
            let Some(editor) = world
                .entity_mut(source)
                .take::<crate::host::editor::EditorBundle>()
            else {
                return;
            };
            world
                .entity_mut(entity)
                .remove::<crate::host::editor::EditorBundle>()
                .insert(editor)
                .remove::<PendingEditor>();
            world.despawn(source);
        });
    }
}

impl Fixture {
    fn new(lines: &[u32]) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().canonicalize().unwrap().join("shared.rs");
        let mut app = App::new();
        let root = directory.path().join("folds.ron");
        FileStore::write(
            &root,
            &Snapshot {
                files: [(path.to_string_lossy().into_owned(), lines.to_vec())].into(),
            },
        )
        .unwrap();
        app.add_plugins((
            vmux_ecs::OperationPlugin,
            FoldStorePlugin,
            MaterializationPlugin,
        ));
        app.world_mut().spawn((
            Root(root),
            ActiveProfile(vmux_ecs::profile::Profile::current()),
        ));
        let mut views = Vec::new();
        for _ in 0..2 {
            let core = crate::edit::Document::new(
                path.clone(),
                "Rust".into(),
                "first:\n  one\nsecond:\n  two\n",
                EditMode::Normal,
            );
            let mut folds = FoldState::default();
            let _ = crate::host::fold::FoldRegionsUpdated::from((&mut folds, &core.buffer.rope));
            views.push(
                app.world_mut()
                    .spawn((
                        FileView { path: path.clone() },
                        crate::host::editor::EditorBundle::new(
                            core,
                            HighlightCache::plain(&path),
                            folds,
                        ),
                    ))
                    .id(),
            );
        }
        app.update();
        let ticket = app
            .world_mut()
            .resource_mut::<Messages<LoadRequest>>()
            .drain()
            .next()
            .unwrap()
            .0;
        Self {
            app,
            ticket,
            views,
            directory,
        }
    }

    fn restore(&mut self) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        loop {
            self.app.update();
            if self
                .app
                .world()
                .get::<crate::host::fold_preferences::Loaded>(self.ticket.owner)
                .is_some()
            {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "fold preferences did not restore"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    fn snapshot(&mut self) -> Snapshot {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        loop {
            self.app.update();
            let state = self.app.world().get::<State>(self.ticket.owner).unwrap();
            assert!(
                vmux_ecs::store::StateOps(state).error().is_none(),
                "fold save failed: {:?}",
                vmux_ecs::store::StateOps(state).error()
            );
            if !vmux_ecs::store::StateOps(state).is_dirty()
                && vmux_ecs::store::StateOps(state).saving().is_none()
            {
                return FileStore::read(&self.ticket.path).unwrap();
            }
            assert!(
                std::time::Instant::now() < deadline,
                "fold preferences did not save"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    fn regions(&mut self, index: usize, headers: &[u32]) {
        let regions: Vec<FoldRegion> = headers
            .iter()
            .map(|start| FoldRegion {
                start: *start,
                end: start + 1,
            })
            .collect();
        let mut editor =
            crate::host::editor::Edit::get_mut(self.app.world_mut(), self.views[index]).unwrap();
        let _ = crate::host::fold::FoldRegionsUpdated::from((&mut *editor.folds, regions));
    }

    fn toggle(&mut self, index: usize, line: u32) {
        let mut editor =
            crate::host::editor::Edit::get_mut(self.app.world_mut(), self.views[index]).unwrap();
        let _ = crate::host::fold::FoldHeaderToggled::from((&mut *editor.folds, line));
        self.app
            .world_mut()
            .entity_mut(self.views[index])
            .insert(FoldsDirty);
    }

    fn collapsed(&self, index: usize) -> std::collections::HashSet<u32> {
        crate::host::editor::Edit::read(self.app.world(), self.views[index])
            .unwrap()
            .folds
            .collapsed
            .clone()
    }
}

#[test]
fn changing_local_regions_does_not_expand_stored_folds_in_other_views() {
    for project_before_toggle in [false, true] {
        let mut fixture = Fixture::new(&[0]);
        fixture.restore();
        fixture.regions(0, &[2]);
        if project_before_toggle {
            fixture.app.update();
        }
        fixture.toggle(0, 2);
        fixture.app.update();
        assert_eq!(fixture.collapsed(0), std::collections::HashSet::from([2]));
        assert_eq!(
            fixture.collapsed(1),
            std::collections::HashSet::from([0, 2])
        );
        let path = fixture
            .app
            .world()
            .get::<FileView>(fixture.views[0])
            .unwrap()
            .path
            .to_string_lossy()
            .into_owned();
        assert_eq!(fixture.snapshot().files[&path], [0, 2]);
    }
}

#[test]
fn stored_folds_apply_when_their_regions_arrive_without_a_preference_revision() {
    let mut fixture = Fixture::new(&[2]);
    fixture.regions(0, &[0]);
    fixture.restore();
    assert!(fixture.collapsed(0).is_empty());
    assert_eq!(fixture.collapsed(1), std::collections::HashSet::from([2]));
    fixture.regions(0, &[0, 2]);
    fixture.app.update();
    assert_eq!(fixture.collapsed(0), std::collections::HashSet::from([2]));
}

#[test]
fn separate_native_views_share_changes_without_copying_local_fold_regions() {
    let mut fixture = Fixture::new(&[]);
    fixture.restore();
    fixture.toggle(0, 0);
    fixture.toggle(1, 2);
    fixture.app.update();
    assert_eq!(
        fixture.collapsed(0),
        std::collections::HashSet::from([0, 2])
    );
    assert_eq!(
        fixture.collapsed(1),
        std::collections::HashSet::from([0, 2])
    );
    let snapshot = fixture.snapshot();
    let path = fixture
        .app
        .world()
        .get::<FileView>(fixture.views[0])
        .unwrap()
        .path
        .to_string_lossy();
    assert_eq!(snapshot.files[path.as_ref()], [0, 2]);
}

#[test]
fn a_local_fold_intent_survives_pending_restore_and_preserves_other_stored_lines() {
    let mut fixture = Fixture::new(&[2]);
    fixture.toggle(0, 0);
    fixture.restore();
    assert_eq!(fixture.collapsed(0), std::collections::HashSet::from([0]));
    fixture.app.update();
    assert_eq!(
        fixture.collapsed(0),
        std::collections::HashSet::from([0, 2])
    );
    assert_eq!(
        fixture.collapsed(1),
        std::collections::HashSet::from([0, 2])
    );
}

#[test]
fn navigation_refuses_pending_fold_changes_for_the_previous_file() {
    let mut fixture = Fixture::new(&[]);
    fixture.restore();
    fixture.toggle(0, 0);
    fixture
        .app
        .world_mut()
        .get_mut::<FileView>(fixture.views[0])
        .unwrap()
        .path = fixture.directory.path().join("other.rs");
    fixture.app.update();
    let snapshot = fixture.snapshot();
    assert!(snapshot.files.values().all(Vec::is_empty));
    assert!(fixture.collapsed(1).is_empty());
}

#[test]
fn reloading_the_same_file_projects_its_durable_folds_into_the_new_editor() {
    let mut fixture = Fixture::new(&[0, 2]);
    fixture.restore();
    let entity = fixture.views[0];
    let path = fixture
        .app
        .world()
        .get::<FileView>(entity)
        .unwrap()
        .path
        .clone();
    let core = crate::edit::Document::new(
        path.clone(),
        "Rust".into(),
        "first:\n  one\nsecond:\n  two\n",
        EditMode::Normal,
    );
    let mut folds = FoldState::default();
    let _ = crate::host::fold::FoldRegionsUpdated::from((&mut folds, &core.buffer.rope));
    let source = fixture
        .app
        .world_mut()
        .spawn((
            crate::host::editor::EditorBundle::new(core, HighlightCache::plain(&path), folds),
            ChildOf(entity),
        ))
        .id();
    fixture
        .app
        .world_mut()
        .entity_mut(entity)
        .insert(PendingEditor(source));
    fixture.app.update();
    assert_eq!(
        fixture.collapsed(0),
        std::collections::HashSet::from([0, 2])
    );
}
