use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use vmux_contract::{Bookmark, Folder};
use vmux_ecs::{PageMetadata, Pin, RecentsList, RedoRequest, UndoRequest, UndoToast, Uuid};

use super::super::{
    AddRequest, CreateFolderRequest, DeletedBookmark, DeletedFolder, PinUrlRequest,
    RemoveFolderRequest, RemoveRequest, ToggleForUrlRequest,
};
use super::{BookmarkFixture, metadata};

#[test]
fn remove_bookmark_records_undo_and_restores_with_folder_and_recents() {
    let mut fixture = BookmarkFixture::new();
    fixture.send(CreateFolderRequest {
        name: "Docs".into(),
        parent: None,
    });
    let fid = fixture.folder_uuid();
    fixture.send(AddRequest {
        metadata: PageMetadata {
            title: "Rust Book".into(),
            url: "https://doc.rust-lang.org/book/".into(),
            ..Default::default()
        },
        folder: Some(fid),
    });
    assert_eq!(
        fixture
            .world_mut()
            .query::<&RecentsList<String, PageMetadata>>()
            .single(fixture.world())
            .unwrap()
            .entries
            .len(),
        1
    );
    let uuid = fixture.bookmark_uuid();
    fixture.send(RemoveRequest { uuid: uuid.clone() });

    assert_eq!(fixture.count::<With<Bookmark>>(), 0);
    assert!(
        fixture
            .world_mut()
            .query::<&RecentsList<String, PageMetadata>>()
            .single(fixture.world())
            .unwrap()
            .entries
            .is_empty()
    );
    assert_eq!(
        fixture
            .world_mut()
            .query::<&UndoToast<DeletedBookmark>>()
            .single(fixture.world())
            .unwrap()
            .entry
            .as_ref()
            .map(|entry| entry.label.as_str()),
        Some("Rust Book")
    );

    fixture.send(UndoRequest::<DeletedBookmark>::default());
    assert_eq!(fixture.count::<With<Bookmark>>(), 1);
    assert_eq!(fixture.count::<(With<Bookmark>, With<ChildOf>)>(), 1);
    assert_eq!(fixture.bookmark_uuid(), uuid);
    assert_eq!(
        fixture
            .world_mut()
            .query::<&RecentsList<String, PageMetadata>>()
            .single(fixture.world())
            .unwrap()
            .entries
            .len(),
        1
    );

    fixture.send(RedoRequest::<DeletedBookmark>::default());
    assert_eq!(fixture.count::<With<Bookmark>>(), 0);
    assert!(
        fixture
            .world_mut()
            .query::<&RecentsList<String, PageMetadata>>()
            .single(fixture.world())
            .unwrap()
            .entries
            .is_empty()
    );
}

#[test]
fn undo_restores_removed_bookmark_component_on_pinned_entity_without_duplicating() {
    let mut fixture = BookmarkFixture::new();
    fixture.send(PinUrlRequest {
        metadata: metadata("Pinned"),
    });
    fixture.send(ToggleForUrlRequest {
        metadata: metadata("Pinned"),
    });
    let uuid = fixture.bookmark_uuid();
    fixture.send(RemoveRequest { uuid });
    assert_eq!(fixture.count::<With<Bookmark>>(), 0);
    assert_eq!(fixture.count::<With<Pin>>(), 1);

    fixture.send(UndoRequest::<DeletedBookmark>::default());
    assert_eq!(fixture.count::<With<Bookmark>>(), 1);
    assert_eq!(fixture.count::<With<Pin>>(), 1);
    assert_eq!(fixture.count::<With<Uuid>>(), 1);
}

#[test]
fn remove_folder_undo_restores_folder_and_reattaches_children() {
    let mut fixture = BookmarkFixture::new();
    fixture.send(CreateFolderRequest {
        name: "Work".into(),
        parent: None,
    });
    let (_, work_uuid) = fixture.folder_named("Work");
    fixture.send(CreateFolderRequest {
        name: "PRs".into(),
        parent: Some(work_uuid),
    });
    let (_, prs_uuid) = fixture.folder_named("PRs");
    fixture.send(AddRequest {
        metadata: metadata("Open PR"),
        folder: Some(prs_uuid.clone()),
    });
    fixture.send(RemoveFolderRequest {
        uuid: prs_uuid.clone(),
    });
    assert_eq!(fixture.count::<With<Folder>>(), 1);

    fixture.send(UndoRequest::<DeletedFolder>::default());
    assert_eq!(fixture.count::<With<Folder>>(), 2);
    let (restored_folder, restored_uuid) = fixture.folder_named("PRs");
    assert_eq!(restored_uuid, prs_uuid);
    let world = fixture.world_mut();
    let bookmark = world
        .query_filtered::<Entity, With<Bookmark>>()
        .single(world)
        .unwrap();
    assert_eq!(
        fixture.world().get::<ChildOf>(bookmark).unwrap().get(),
        restored_folder
    );

    fixture.send(RedoRequest::<DeletedFolder>::default());
    assert_eq!(fixture.count::<With<Folder>>(), 1);
}
