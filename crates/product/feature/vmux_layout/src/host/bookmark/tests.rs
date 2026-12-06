use bevy::prelude::*;
use vmux_ecs::{Bookmark, Folder, PageMetadata, Uuid};

use super::BookmarkPlugin;

mod entries;
mod input;

fn test_app() -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, crate::LayoutContractPlugin, BookmarkPlugin));
    app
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
