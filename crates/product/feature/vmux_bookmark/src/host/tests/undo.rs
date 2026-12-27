use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use vmux_ecs::{
    Bookmark, Folder, PageMetadata, Pin, RecentsList, RedoRequest, UndoRequest, UndoToast, Uuid,
};

use super::super::{
    AddRequest, CreateFolderRequest, DeletedBookmark, DeletedFolder, PinUrlRequest,
    RemoveFolderRequest, RemoveRequest, ToggleForUrlRequest,
};
use super::{TestRequest, bookmark_uuid, count, folder_named, folder_uuid, metadata, test_app};

#[test]
fn remove_bookmark_records_undo_and_restores_with_folder_and_recents() {
    let mut app = test_app();
    TestRequest::send(&mut app, CreateFolderRequest::root("Docs"));
    let fid = folder_uuid(&mut app);
    TestRequest::send(
        &mut app,
        AddRequest {
            metadata: PageMetadata {
                title: "Rust Book".into(),
                url: "https://doc.rust-lang.org/book/".into(),
                ..Default::default()
            },
            folder: Some(fid),
        },
    );
    assert_eq!(
        app.world_mut()
            .query::<&RecentsList<String, PageMetadata>>()
            .single(app.world())
            .unwrap()
            .entries
            .len(),
        1
    );
    let uuid = bookmark_uuid(&mut app);
    TestRequest::send(&mut app, RemoveRequest { uuid: uuid.clone() });

    assert_eq!(count::<With<Bookmark>>(&mut app), 0);
    assert!(
        app.world_mut()
            .query::<&RecentsList<String, PageMetadata>>()
            .single(app.world())
            .unwrap()
            .entries
            .is_empty()
    );
    assert_eq!(
        app.world_mut()
            .query::<&UndoToast<DeletedBookmark>>()
            .single(app.world())
            .unwrap()
            .entry
            .as_ref()
            .map(|entry| entry.label.as_str()),
        Some("Rust Book")
    );

    TestRequest::send(&mut app, UndoRequest::<DeletedBookmark>::default());
    assert_eq!(count::<With<Bookmark>>(&mut app), 1);
    assert_eq!(count::<(With<Bookmark>, With<ChildOf>)>(&mut app), 1);
    assert_eq!(bookmark_uuid(&mut app), uuid);
    assert_eq!(
        app.world_mut()
            .query::<&RecentsList<String, PageMetadata>>()
            .single(app.world())
            .unwrap()
            .entries
            .len(),
        1
    );

    TestRequest::send(&mut app, RedoRequest::<DeletedBookmark>::default());
    assert_eq!(count::<With<Bookmark>>(&mut app), 0);
    assert!(
        app.world_mut()
            .query::<&RecentsList<String, PageMetadata>>()
            .single(app.world())
            .unwrap()
            .entries
            .is_empty()
    );
}

#[test]
fn undo_restores_removed_bookmark_component_on_pinned_entity_without_duplicating() {
    let mut app = test_app();
    TestRequest::send(
        &mut app,
        PinUrlRequest {
            metadata: metadata("Pinned"),
        },
    );
    TestRequest::send(
        &mut app,
        ToggleForUrlRequest {
            metadata: metadata("Pinned"),
        },
    );
    let uuid = bookmark_uuid(&mut app);
    TestRequest::send(&mut app, RemoveRequest { uuid });
    assert_eq!(count::<With<Bookmark>>(&mut app), 0);
    assert_eq!(count::<With<Pin>>(&mut app), 1);

    TestRequest::send(&mut app, UndoRequest::<DeletedBookmark>::default());
    assert_eq!(count::<With<Bookmark>>(&mut app), 1);
    assert_eq!(count::<With<Pin>>(&mut app), 1);
    assert_eq!(count::<With<Uuid>>(&mut app), 1);
}

#[test]
fn remove_folder_undo_restores_folder_and_reattaches_children() {
    let mut app = test_app();
    TestRequest::send(&mut app, CreateFolderRequest::root("Work"));
    let (_, work_uuid) = folder_named(&mut app, "Work");
    TestRequest::send(&mut app, CreateFolderRequest::child("PRs", work_uuid));
    let (_, prs_uuid) = folder_named(&mut app, "PRs");
    TestRequest::send(
        &mut app,
        AddRequest {
            metadata: metadata("Open PR"),
            folder: Some(prs_uuid.clone()),
        },
    );
    TestRequest::send(
        &mut app,
        RemoveFolderRequest {
            uuid: prs_uuid.clone(),
        },
    );
    assert_eq!(count::<With<Folder>>(&mut app), 1);

    TestRequest::send(&mut app, UndoRequest::<DeletedFolder>::default());
    assert_eq!(count::<With<Folder>>(&mut app), 2);
    let (restored_folder, restored_uuid) = folder_named(&mut app, "PRs");
    assert_eq!(restored_uuid, prs_uuid);
    let bookmark = app
        .world_mut()
        .query_filtered::<Entity, With<Bookmark>>()
        .single(app.world())
        .unwrap();
    assert_eq!(
        app.world().get::<ChildOf>(bookmark).unwrap().get(),
        restored_folder
    );

    TestRequest::send(&mut app, RedoRequest::<DeletedFolder>::default());
    assert_eq!(count::<With<Folder>>(&mut app), 1);
}
