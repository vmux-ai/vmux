use std::path::PathBuf;

use bevy::prelude::*;
use vmux_ecs::profile::{Product, ProfilePaths};
use vmux_ecs::store::{AutoSave, StorePath};
use vmux_ecs::{Bookmark, Folder, PageMetadata, Uuid};

use crate::store::BookmarkStore;

use super::runtime::BookmarkRuntimePlugin;
use super::{AddRequest, BookmarkPlugin, CreateFolderRequest};

mod entries;
mod input;

fn test_app() -> App {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        vmux_command::CommandRuntimePlugin,
        BookmarkRuntimePlugin,
    ));
    app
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

    let mut app = App::new();
    app.init_resource::<vmux_setting::AppearanceSettings>()
        .add_message::<vmux_menu::Selection>()
        .add_plugins((
            MinimalPlugins,
            bevy::asset::AssetPlugin::default(),
            vmux_ecs::time::TimePlugin,
            vmux_ecs::UiIpcPlugin,
            vmux_ecs::agent::AgentRequestDispatchPlugin,
            vmux_feature::RegistryPlugin,
            vmux_ecs::PrimitivesPlugin,
            vmux_command::CommandRuntimePlugin,
            BookmarkPlugin,
        ));
    app.update();
    TestRequest::send(&mut app, CreateFolderRequest::root("Work"));
    TestRequest::send(
        &mut app,
        AddRequest {
            metadata: metadata("A"),
            folder: None,
        },
    );
    app.update();

    assert_eq!(count::<With<Folder>>(&mut app), 1);
    assert_eq!(count::<With<Bookmark>>(&mut app), 1);
    assert_eq!(count::<With<AutoSave<BookmarkStore>>>(&mut app), 0);
    assert_eq!(count::<With<StorePath>>(&mut app), 0);
    assert!(!isolated_bookmarks.exists());

    let after_personal = personal_bookmarks
        .as_ref()
        .and_then(|path| std::fs::metadata(path).ok())
        .map(|meta| (meta.len(), meta.modified().ok()));
    assert_eq!(before_personal, after_personal);
}

struct TestRequest;

impl TestRequest {
    fn send<M: Message>(app: &mut App, request: M) {
        app.world_mut().resource_mut::<Messages<M>>().write(request);
        app.update();
    }
}

fn count<F: bevy::ecs::query::QueryFilter>(app: &mut App) -> usize {
    app.world_mut()
        .query_filtered::<Entity, F>()
        .iter(app.world())
        .count()
}

fn metadata(title: &str) -> PageMetadata {
    PageMetadata {
        title: title.to_string(),
        url: "https://a.test".to_string(),
        ..default()
    }
}

fn folder_uuid(app: &mut App) -> String {
    app.world_mut()
        .query_filtered::<&Uuid, With<Folder>>()
        .single(app.world())
        .unwrap()
        .0
        .clone()
}

fn folder_named(app: &mut App, target: &str) -> (Entity, String) {
    app.world_mut()
        .query_filtered::<(Entity, &Name, &Uuid), With<Folder>>()
        .iter(app.world())
        .find(|(_, name, _)| name.as_str() == target)
        .map(|(entity, _, uuid)| (entity, uuid.0.clone()))
        .unwrap()
}

fn bookmark_uuid(app: &mut App) -> String {
    app.world_mut()
        .query_filtered::<&Uuid, With<Bookmark>>()
        .single(app.world())
        .unwrap()
        .0
        .clone()
}
