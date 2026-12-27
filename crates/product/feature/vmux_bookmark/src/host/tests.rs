use std::ops::{Deref, DerefMut};
use std::path::PathBuf;

use bevy_app::TaskPoolPlugin;
use bevy_asset::AssetPlugin;
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryFilter;
use vmux_contract::agent::AgentRequestDispatchPlugin;
use vmux_contract::{Bookmark, Folder};
use vmux_ecs::{PageMetadata, Pin, Uuid};
use vmux_feature::RegistryPlugin;
use vmux_feature::command::CommandRuntimePlugin;
use vmux_profile::{Product, ProfilePaths};
use vmux_store::{AutoSave, StorePath};
use vmux_test::{ScheduleAmbiguityPlugin, TestApp};

use crate::store::BookmarkStore;

use super::runtime::BookmarkRuntimePlugin;
use super::{AddRequest, BookmarkPlugin, CreateFolderRequest};

mod entries;
mod input;
mod undo;

struct BookmarkFixture {
    app: TestApp,
}

impl BookmarkFixture {
    fn new() -> Self {
        let app = TestApp::default().with_plugins((
            ScheduleAmbiguityPlugin::IGNORE,
            TaskPoolPlugin::default(),
            bevy_time::TimePlugin,
            CommandRuntimePlugin,
            BookmarkRuntimePlugin,
        ));
        Self { app }
    }

    fn full() -> Self {
        let mut app = TestApp::default().with_plugins((
            ScheduleAmbiguityPlugin::IGNORE,
            TaskPoolPlugin::default(),
            bevy_time::TimePlugin,
            AssetPlugin::default(),
            AgentRequestDispatchPlugin,
            RegistryPlugin,
            CommandRuntimePlugin,
            BookmarkPlugin,
        ));
        app.add_message::<vmux_window::menu::Selection>();
        app.update();
        Self { app }
    }

    fn count<F: QueryFilter>(&mut self) -> usize {
        let world = self.app.world_mut();
        world.query_filtered::<Entity, F>().iter(world).count()
    }

    fn folder_uuid(&mut self) -> String {
        let world = self.app.world_mut();
        world
            .query_filtered::<&Uuid, With<Folder>>()
            .single(world)
            .unwrap()
            .0
            .clone()
    }

    fn folder_named(&mut self, target: &str) -> (Entity, String) {
        let world = self.app.world_mut();
        world
            .query_filtered::<(Entity, &Name, &Uuid), With<Folder>>()
            .iter(world)
            .find(|(_, name, _)| name.as_str() == target)
            .map(|(entity, _, uuid)| (entity, uuid.0.clone()))
            .unwrap()
    }

    fn bookmark_uuid(&mut self) -> String {
        let world = self.app.world_mut();
        world
            .query_filtered::<&Uuid, With<Bookmark>>()
            .single(world)
            .unwrap()
            .0
            .clone()
    }

    fn pin_uuid(&mut self) -> String {
        let world = self.app.world_mut();
        world
            .query_filtered::<&Uuid, With<Pin>>()
            .single(world)
            .unwrap()
            .0
            .clone()
    }

    fn bookmark_title(&mut self) -> String {
        let world = self.app.world_mut();
        world
            .query_filtered::<&PageMetadata, With<Bookmark>>()
            .single(world)
            .unwrap()
            .title
            .clone()
    }
}

impl Deref for BookmarkFixture {
    type Target = TestApp;

    fn deref(&self) -> &Self::Target {
        &self.app
    }
}

impl DerefMut for BookmarkFixture {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.app
    }
}

fn native_personal_bookmarks_path() -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME")?);
    #[cfg(target_os = "macos")]
    let base = home.join("Library/Application Support");
    #[cfg(not(target_os = "macos"))]
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| home.join(".local/share"));
    Some(
        base.join(Product::data_name())
            .join("profiles/personal/bookmarks.ron"),
    )
}

#[test]
fn bookmark_plugin_without_current_profile_writes_nothing_to_disk() {
    let personal_bookmarks = native_personal_bookmarks_path();
    let before_personal = personal_bookmarks
        .as_ref()
        .and_then(|path| std::fs::metadata(path).ok())
        .map(|meta| (meta.len(), meta.modified().ok()));
    let isolated_bookmarks = ProfilePaths::current().profile().join("bookmarks.ron");
    let _ = std::fs::remove_file(&isolated_bookmarks);

    let mut fixture = BookmarkFixture::full();
    fixture.send(CreateFolderRequest::root("Work"));
    fixture.send(AddRequest {
        metadata: metadata("A"),
        folder: None,
    });
    fixture.update();

    assert_eq!(fixture.count::<With<Folder>>(), 1);
    assert_eq!(fixture.count::<With<Bookmark>>(), 1);
    assert_eq!(fixture.count::<With<AutoSave<BookmarkStore>>>(), 0);
    assert_eq!(fixture.count::<With<StorePath>>(), 0);
    assert!(!isolated_bookmarks.exists());

    let after_personal = personal_bookmarks
        .as_ref()
        .and_then(|path| std::fs::metadata(path).ok())
        .map(|meta| (meta.len(), meta.modified().ok()));
    assert_eq!(before_personal, after_personal);
}

fn metadata(title: &str) -> PageMetadata {
    PageMetadata {
        title: title.to_string(),
        url: "https://a.test".to_string(),
        ..Default::default()
    }
}
