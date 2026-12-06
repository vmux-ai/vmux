use bevy::ecs::relationship::Relationship;
use bevy::prelude::*;
use vmux_api::PageIcon;
use vmux_ecs::page::PageManifest;
use vmux_ecs::{Bookmark, BookmarkOrder, Collapsed, Folder, PageMetadata, Pin, Uuid};

use crate::stack::Stack;

use super::super::{
    AddRequest, CreateFolderRequest, MoveFolderRequest, MovePinRequest, MoveRequest, PinRequest,
    PinUrlRequest, RemoveFolderRequest, RemoveRequest, RenameRequest, ReorderPinRequest,
    ToggleFolderRequest, ToggleForUrlRequest, UnpinRequest,
};
use super::{TestRequest, bookmark_uuid, count, folder_named, folder_uuid, metadata, test_app};

#[test]
fn add_creates_bookmark_entity() {
    let mut app = test_app();
    TestRequest::send(
        &mut app,
        AddRequest {
            metadata: metadata("A"),
            folder: None,
        },
    );
    let bookmarks = count::<With<Bookmark>>(&mut app);
    assert_eq!(bookmarks, 1);
}

#[test]
fn add_accepts_any_page_url() {
    let mut app = test_app();
    for url in [
        "vmux://projects/",
        "https://example.com/docs",
        "file:///tmp/readme.md",
    ] {
        TestRequest::send(
            &mut app,
            AddRequest {
                metadata: PageMetadata {
                    title: url.into(),
                    url: url.into(),
                    ..default()
                },
                folder: None,
            },
        );
    }
    let mut urls = app
        .world_mut()
        .query_filtered::<&PageMetadata, With<Bookmark>>()
        .iter(app.world())
        .map(|metadata| metadata.url.clone())
        .collect::<Vec<_>>();
    urls.sort();
    assert_eq!(
        urls,
        [
            "file:///tmp/readme.md",
            "https://example.com/docs",
            "vmux://projects/",
        ]
    );
}

#[test]
fn reorder_pin_moves_source_to_target_slot() {
    let mut app = test_app();
    for (uuid, order) in [("a", 2), ("b", 5), ("c", 9)] {
        app.world_mut()
            .spawn((Pin, Uuid(uuid.into()), metadata(uuid), BookmarkOrder(order)));
    }

    TestRequest::send(
        &mut app,
        ReorderPinRequest {
            uuid: "a".into(),
            target_uuid: "c".into(),
        },
    );

    let mut pins = app
        .world_mut()
        .query_filtered::<(&Uuid, &BookmarkOrder), With<Pin>>()
        .iter(app.world())
        .map(|(uuid, order)| (order.0, uuid.0.clone()))
        .collect::<Vec<_>>();
    pins.sort();
    assert_eq!(pins, [(2, "b".into()), (5, "c".into()), (9, "a".into())]);
}

#[test]
fn bookmark_entities_are_not_space_save_entities() {
    let mut app = test_app();
    TestRequest::send(
        &mut app,
        AddRequest {
            metadata: metadata("A"),
            folder: None,
        },
    );
    TestRequest::send(&mut app, CreateFolderRequest::root("PRs"));
    assert_eq!(count::<With<moonshine_save::prelude::Save>>(&mut app), 0);
}

#[test]
fn add_preserves_page_metadata() {
    let mut app = test_app();
    let expected = PageMetadata {
        title: "Start".into(),
        url: "vmux://start/".into(),
        icon: PageIcon::Builtin(vmux_api::BuiltinIcon::Sparkles),
        bg_color: Some("#111111".into()),
    };
    TestRequest::send(
        &mut app,
        AddRequest {
            metadata: expected.clone(),
            folder: None,
        },
    );
    let actual = app
        .world_mut()
        .query_filtered::<&PageMetadata, With<Bookmark>>()
        .single(app.world())
        .unwrap();
    assert_eq!(actual, &expected);
}

#[test]
fn live_page_icon_replaces_the_bookmark_icon_without_renaming_it() {
    let mut app = test_app();
    let bookmark = app
        .world_mut()
        .spawn((
            Bookmark,
            PageMetadata {
                title: "Renamed bookmark".into(),
                url: "https://a.test".into(),
                icon: PageIcon::Favicon("https://old.test/icon.png".into()),
                bg_color: None,
            },
        ))
        .id();
    app.world_mut().spawn((
        Stack::default(),
        PageMetadata {
            title: "Live title".into(),
            url: "https://a.test".into(),
            icon: PageIcon::Favicon("https://a.test/favicon.ico".into()),
            bg_color: None,
        },
    ));

    app.update();

    let metadata = app.world().get::<PageMetadata>(bookmark).unwrap();
    assert_eq!(metadata.title, "Renamed bookmark");
    assert_eq!(
        metadata.icon,
        PageIcon::Favicon("https://a.test/favicon.ico".into())
    );
}

#[test]
fn live_page_title_replaces_a_seeded_url_title() {
    let mut app = test_app();
    let bookmark = app
        .world_mut()
        .spawn((
            Pin,
            PageMetadata {
                title: "vmux://history/".into(),
                url: "vmux://history/".into(),
                icon: PageIcon::None,
                bg_color: None,
            },
        ))
        .id();
    app.world_mut().spawn((
        Stack::default(),
        PageMetadata {
            title: "History".into(),
            url: "vmux://history/".into(),
            icon: PageIcon::Favicon("vmux://history/assets/favicons/history.svg".into()),
            bg_color: None,
        },
    ));

    app.update();

    let metadata = app.world().get::<PageMetadata>(bookmark).unwrap();
    assert_eq!(metadata.title, "History");
    assert_eq!(
        metadata.icon,
        PageIcon::Favicon("vmux://history/assets/favicons/history.svg".into())
    );
}

#[test]
fn manifest_fills_seeded_internal_bookmark_metadata() {
    let mut app = test_app();
    let bookmark = app
        .world_mut()
        .spawn((
            Pin,
            PageMetadata {
                title: "vmux://simulator/".into(),
                url: "vmux://simulator/".into(),
                icon: PageIcon::None,
                bg_color: None,
            },
        ))
        .id();
    app.world_mut().spawn(PageManifest {
        route: "vmux://simulator/",
        url: "vmux://simulator/",
        asset_host: "simulator",
        owns_subtree: true,
        title: "Simulator",
        title_message_id: None,
        replaces_command: None,
        keywords: &[],
        icon: Some(vmux_api::BuiltinIcon::Smartphone),
        command_bar: true,
        startup: false,
        reports_title: false,
        placement: vmux_ecs::page::PagePlacement::DEFAULT,
    });

    app.update();

    let metadata = app.world().get::<PageMetadata>(bookmark).unwrap();
    assert_eq!(metadata.title, "Simulator");
    assert_eq!(
        metadata.icon,
        PageIcon::Builtin(vmux_api::BuiltinIcon::Smartphone)
    );
}

#[test]
fn live_page_without_an_icon_keeps_the_bookmark_stable_while_loading() {
    let mut app = test_app();
    let bookmark = app
        .world_mut()
        .spawn((
            Bookmark,
            PageMetadata {
                title: "A".into(),
                url: "https://a.test".into(),
                icon: PageIcon::Favicon("https://old.test/icon.png".into()),
                bg_color: None,
            },
        ))
        .id();
    app.world_mut().spawn((
        Stack::default(),
        PageMetadata {
            title: "A".into(),
            url: "https://a.test".into(),
            icon: PageIcon::None,
            bg_color: None,
        },
    ));

    app.update();

    assert_eq!(
        app.world().get::<PageMetadata>(bookmark).unwrap().icon,
        PageIcon::Favicon("https://old.test/icon.png".into())
    );
}

#[test]
fn toggle_for_url_is_idempotent_add_then_remove() {
    let mut app = test_app();
    let op = || ToggleForUrlRequest {
        metadata: metadata("A"),
    };
    TestRequest::send(&mut app, op());
    let bookmarks = count::<With<Bookmark>>(&mut app);
    assert_eq!(bookmarks, 1);
    TestRequest::send(&mut app, op());
    assert_eq!(count::<With<Bookmark>>(&mut app), 0);
}

#[test]
fn remove_despawns_by_uuid() {
    let mut app = test_app();
    TestRequest::send(
        &mut app,
        AddRequest {
            metadata: metadata("A"),
            folder: None,
        },
    );
    let uuid = app
        .world_mut()
        .query_filtered::<&Uuid, With<Bookmark>>()
        .single(app.world())
        .unwrap()
        .0
        .clone();
    TestRequest::send(&mut app, RemoveRequest { uuid });
    assert_eq!(count::<With<Bookmark>>(&mut app), 0);
}

#[test]
fn remove_bookmark_keeps_pin() {
    let mut app = test_app();
    TestRequest::send(
        &mut app,
        PinUrlRequest {
            metadata: metadata("A"),
        },
    );
    let uuid = app
        .world_mut()
        .query_filtered::<&Uuid, With<Pin>>()
        .single(app.world())
        .unwrap()
        .0
        .clone();
    TestRequest::send(
        &mut app,
        ToggleForUrlRequest {
            metadata: metadata("A"),
        },
    );
    TestRequest::send(&mut app, RemoveRequest { uuid });
    assert_eq!(count::<With<Bookmark>>(&mut app), 0);
    assert_eq!(count::<With<Pin>>(&mut app), 1);
}

#[test]
fn add_into_folder_sets_childof() {
    let mut app = test_app();
    TestRequest::send(&mut app, CreateFolderRequest::root("PRs"));
    let fid = folder_uuid(&mut app);
    TestRequest::send(
        &mut app,
        AddRequest {
            metadata: metadata("A"),
            folder: Some(fid),
        },
    );
    assert_eq!(count::<(With<Bookmark>, With<ChildOf>)>(&mut app), 1);
}

#[test]
fn folders_can_be_nested() {
    let mut app = test_app();
    TestRequest::send(&mut app, CreateFolderRequest::root("Work"));
    let (parent, parent_uuid) = folder_named(&mut app, "Work");
    TestRequest::send(&mut app, CreateFolderRequest::child("PRs", parent_uuid));
    let (child, _) = folder_named(&mut app, "PRs");
    assert_eq!(app.world().get::<ChildOf>(child).unwrap().get(), parent);
}

#[test]
fn moving_folder_rejects_descendant_cycle() {
    let mut app = test_app();
    TestRequest::send(&mut app, CreateFolderRequest::root("Work"));
    let (parent, parent_uuid) = folder_named(&mut app, "Work");
    TestRequest::send(
        &mut app,
        CreateFolderRequest::child("PRs", parent_uuid.clone()),
    );
    let (_, child_uuid) = folder_named(&mut app, "PRs");
    TestRequest::send(
        &mut app,
        MoveFolderRequest {
            uuid: parent_uuid,
            parent: Some(child_uuid),
        },
    );
    assert!(app.world().get::<ChildOf>(parent).is_none());
}

#[test]
fn removing_nested_folder_reparents_children_to_parent() {
    let mut app = test_app();
    TestRequest::send(&mut app, CreateFolderRequest::root("Work"));
    let (parent, parent_uuid) = folder_named(&mut app, "Work");
    TestRequest::send(&mut app, CreateFolderRequest::child("PRs", parent_uuid));
    let (_, child_uuid) = folder_named(&mut app, "PRs");
    TestRequest::send(
        &mut app,
        AddRequest {
            metadata: metadata("A"),
            folder: Some(child_uuid.clone()),
        },
    );
    TestRequest::send(&mut app, RemoveFolderRequest { uuid: child_uuid });
    let bookmark = app
        .world_mut()
        .query_filtered::<Entity, With<Bookmark>>()
        .single(app.world())
        .unwrap();
    assert_eq!(app.world().get::<ChildOf>(bookmark).unwrap().get(), parent);
}

#[test]
fn add_existing_bookmark_moves_it_into_folder() {
    let mut app = test_app();
    TestRequest::send(
        &mut app,
        AddRequest {
            metadata: metadata("A"),
            folder: None,
        },
    );
    TestRequest::send(&mut app, CreateFolderRequest::root("PRs"));
    let fid = folder_uuid(&mut app);
    TestRequest::send(
        &mut app,
        AddRequest {
            metadata: metadata("A updated"),
            folder: Some(fid),
        },
    );
    let bookmarks = count::<With<Bookmark>>(&mut app);
    assert_eq!(bookmarks, 1);
    assert_eq!(count::<(With<Bookmark>, With<ChildOf>)>(&mut app), 1);
    let title = app
        .world_mut()
        .query_filtered::<&PageMetadata, With<Bookmark>>()
        .single(app.world())
        .unwrap()
        .title
        .clone();
    assert_eq!(title, "A updated");
}

#[test]
fn add_existing_bookmark_without_folder_preserves_parent() {
    let mut app = test_app();
    TestRequest::send(&mut app, CreateFolderRequest::root("PRs"));
    let fid = folder_uuid(&mut app);
    TestRequest::send(
        &mut app,
        AddRequest {
            metadata: metadata("A"),
            folder: Some(fid),
        },
    );
    TestRequest::send(
        &mut app,
        AddRequest {
            metadata: metadata("A updated"),
            folder: None,
        },
    );
    assert_eq!(count::<(With<Bookmark>, With<ChildOf>)>(&mut app), 1);
}

#[test]
fn rename_updates_bookmark_title() {
    let mut app = test_app();
    TestRequest::send(
        &mut app,
        AddRequest {
            metadata: metadata("A"),
            folder: None,
        },
    );
    let uuid = bookmark_uuid(&mut app);
    TestRequest::send(
        &mut app,
        RenameRequest {
            uuid,
            name: "  Renamed  ".into(),
        },
    );
    let title = app
        .world_mut()
        .query_filtered::<&PageMetadata, With<Bookmark>>()
        .single(app.world())
        .unwrap()
        .title
        .clone();
    assert_eq!(title, "Renamed");
}

#[test]
fn move_reparents_bookmark_and_returns_it_to_root() {
    let mut app = test_app();
    TestRequest::send(&mut app, CreateFolderRequest::root("PRs"));
    let fid = folder_uuid(&mut app);
    TestRequest::send(
        &mut app,
        AddRequest {
            metadata: metadata("A"),
            folder: None,
        },
    );
    let uuid = bookmark_uuid(&mut app);
    TestRequest::send(
        &mut app,
        MoveRequest {
            uuid: uuid.clone(),
            folder: Some(fid),
        },
    );
    assert_eq!(count::<(With<Bookmark>, With<ChildOf>)>(&mut app), 1);
    TestRequest::send(&mut app, MoveRequest { uuid, folder: None });
    assert_eq!(count::<(With<Bookmark>, Without<ChildOf>)>(&mut app), 1);
}

#[test]
fn remove_folder_reparents_children_to_top_level() {
    let mut app = test_app();
    TestRequest::send(&mut app, CreateFolderRequest::root("PRs"));
    let fid = folder_uuid(&mut app);
    TestRequest::send(
        &mut app,
        AddRequest {
            metadata: metadata("A"),
            folder: Some(fid.clone()),
        },
    );
    TestRequest::send(&mut app, RemoveFolderRequest { uuid: fid });
    assert_eq!(count::<With<Folder>>(&mut app), 0);
    assert_eq!(count::<(With<Bookmark>, Without<ChildOf>)>(&mut app), 1);
}

#[test]
fn toggle_folder_adds_then_removes_collapsed() {
    let mut app = test_app();
    TestRequest::send(&mut app, CreateFolderRequest::root("PRs"));
    let fid = folder_uuid(&mut app);
    TestRequest::send(&mut app, ToggleFolderRequest { uuid: fid.clone() });
    assert_eq!(count::<With<Collapsed>>(&mut app), 1);
    TestRequest::send(&mut app, ToggleFolderRequest { uuid: fid });
    assert_eq!(count::<With<Collapsed>>(&mut app), 0);
}

#[test]
fn pin_keeps_bookmark_in_its_folder() {
    let mut app = test_app();
    TestRequest::send(&mut app, CreateFolderRequest::root("PRs"));
    let folder = folder_uuid(&mut app);
    TestRequest::send(
        &mut app,
        AddRequest {
            metadata: metadata("A"),
            folder: Some(folder),
        },
    );
    let uuid = app
        .world_mut()
        .query_filtered::<&Uuid, With<Bookmark>>()
        .single(app.world())
        .unwrap()
        .0
        .clone();
    TestRequest::send(&mut app, PinRequest { uuid: uuid.clone() });
    assert_eq!(count::<With<Pin>>(&mut app), 1);
    assert_eq!(
        count::<(With<Bookmark>, With<Pin>, With<ChildOf>)>(&mut app),
        1
    );
    TestRequest::send(&mut app, UnpinRequest { uuid });
    assert_eq!(
        count::<(With<Bookmark>, Without<Pin>, With<ChildOf>)>(&mut app),
        1
    );
}

#[test]
fn pin_url_promotes_existing_bookmark_without_duplication() {
    let mut app = test_app();
    TestRequest::send(&mut app, CreateFolderRequest::root("PRs"));
    let folder = folder_uuid(&mut app);
    TestRequest::send(
        &mut app,
        AddRequest {
            metadata: metadata("A"),
            folder: Some(folder),
        },
    );
    TestRequest::send(
        &mut app,
        PinUrlRequest {
            metadata: metadata("A"),
        },
    );
    let bookmarks = count::<With<Bookmark>>(&mut app);
    assert_eq!(bookmarks, 1);
    assert_eq!(count::<With<Pin>>(&mut app), 1);
    assert_eq!(
        count::<(With<Bookmark>, With<Pin>, With<ChildOf>)>(&mut app),
        1
    );
}

#[test]
fn toggle_bookmark_on_pin_reuses_the_pin_entity() {
    let mut app = test_app();
    TestRequest::send(
        &mut app,
        PinUrlRequest {
            metadata: metadata("A"),
        },
    );
    TestRequest::send(
        &mut app,
        ToggleForUrlRequest {
            metadata: metadata("A"),
        },
    );
    assert_eq!(count::<With<PageMetadata>>(&mut app), 1);
    let bookmarks = count::<With<Bookmark>>(&mut app);
    assert_eq!(bookmarks, 1);
    assert_eq!(count::<With<Pin>>(&mut app), 1);
    TestRequest::send(
        &mut app,
        ToggleForUrlRequest {
            metadata: metadata("A"),
        },
    );
    assert_eq!(count::<With<PageMetadata>>(&mut app), 1);
    assert_eq!(count::<With<Bookmark>>(&mut app), 0);
    assert_eq!(count::<With<Pin>>(&mut app), 1);
}

#[test]
fn move_pin_adds_it_to_a_folder_without_unpinning() {
    let mut app = test_app();
    TestRequest::send(
        &mut app,
        PinUrlRequest {
            metadata: metadata("A"),
        },
    );
    TestRequest::send(&mut app, CreateFolderRequest::root("PRs"));
    let folder = folder_uuid(&mut app);
    let uuid = app
        .world_mut()
        .query_filtered::<&Uuid, With<Pin>>()
        .single(app.world())
        .unwrap()
        .0
        .clone();
    TestRequest::send(
        &mut app,
        MovePinRequest {
            uuid,
            folder: Some(folder),
        },
    );
    assert_eq!(count::<With<Pin>>(&mut app), 1);
    assert_eq!(
        count::<(With<Bookmark>, With<Pin>, With<ChildOf>)>(&mut app),
        1
    );
}
