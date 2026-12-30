use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use vmux_api::{BuiltinIcon, PageIcon};
use vmux_contract::{Bookmark, BookmarkOrder, Folder, Pin};
use vmux_ecs::page::{PageManifest, PagePlacement};
use vmux_ecs::{Collapsed, PageMetadata, Uuid};
use vmux_store::Save;
use vmux_store::snapshot::SaveEntity;

use super::super::{
    AddRequest, CreateFolderRequest, MoveFolderRequest, MovePinRequest, MoveRequest, PinRequest,
    PinUrlRequest, RemoveFolderRequest, RemoveRequest, RenameRequest, ReorderPinRequest,
    ToggleFolderRequest, ToggleForUrlRequest, UnpinRequest,
};
use super::{BookmarkFixture, metadata};

#[test]
fn add_creates_bookmark_entity() {
    let mut fixture = BookmarkFixture::new();
    fixture.send(AddRequest {
        metadata: metadata("A"),
        folder: None,
    });
    assert_eq!(fixture.count::<With<Bookmark>>(), 1);
}

#[test]
fn add_accepts_any_page_url() {
    let mut fixture = BookmarkFixture::new();
    for url in [
        "vmux://projects/",
        "https://example.com/docs",
        "file:///tmp/readme.md",
    ] {
        fixture.send(AddRequest {
            metadata: PageMetadata {
                title: url.into(),
                url: url.into(),
                ..Default::default()
            },
            folder: None,
        });
    }
    let world = fixture.world_mut();
    let mut urls = world
        .query_filtered::<&PageMetadata, With<Bookmark>>()
        .iter(world)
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
    let mut fixture = BookmarkFixture::new();
    for (uuid, order) in [("a", 2), ("b", 5), ("c", 9)] {
        fixture
            .world_mut()
            .spawn((Pin, Uuid(uuid.into()), metadata(uuid), BookmarkOrder(order)));
    }

    fixture.send(ReorderPinRequest {
        uuid: "a".into(),
        target_uuid: "c".into(),
    });

    let world = fixture.world_mut();
    let mut pins = world
        .query_filtered::<(&Uuid, &BookmarkOrder), With<Pin>>()
        .iter(world)
        .map(|(uuid, order)| (order.0, uuid.0.clone()))
        .collect::<Vec<_>>();
    pins.sort();
    assert_eq!(pins, [(2, "b".into()), (5, "c".into()), (9, "a".into())]);
}

#[test]
fn bookmark_entities_are_not_space_save_entities() {
    let mut fixture = BookmarkFixture::new();
    fixture.send(AddRequest {
        metadata: metadata("A"),
        folder: None,
    });
    fixture.send(CreateFolderRequest {
        name: "PRs".into(),
        parent: None,
    });
    assert_eq!(fixture.count::<With<Save>>(), 0);
    assert_eq!(fixture.count::<With<SaveEntity>>(), 0);
}

#[test]
fn add_preserves_page_metadata() {
    let mut fixture = BookmarkFixture::new();
    let expected = PageMetadata {
        title: "Start".into(),
        url: "vmux://start/".into(),
        icon: PageIcon::Builtin(BuiltinIcon::Sparkles),
        bg_color: Some("#111111".into()),
    };
    fixture.send(AddRequest {
        metadata: expected.clone(),
        folder: None,
    });
    let world = fixture.world_mut();
    let actual = world
        .query_filtered::<&PageMetadata, With<Bookmark>>()
        .single(world)
        .unwrap();
    assert_eq!(actual, &expected);
}

#[test]
fn live_page_icon_replaces_the_bookmark_icon_without_renaming_it() {
    let mut fixture = BookmarkFixture::new();
    let bookmark = fixture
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
    fixture.world_mut().spawn(PageMetadata {
        title: "Live title".into(),
        url: "https://a.test".into(),
        icon: PageIcon::Favicon("https://a.test/favicon.ico".into()),
        bg_color: None,
    });

    fixture.update();

    let metadata = fixture.world().get::<PageMetadata>(bookmark).unwrap();
    assert_eq!(metadata.title, "Renamed bookmark");
    assert_eq!(
        metadata.icon,
        PageIcon::Favicon("https://a.test/favicon.ico".into())
    );
}

#[test]
fn live_page_title_replaces_a_seeded_url_title() {
    let mut fixture = BookmarkFixture::new();
    let bookmark = fixture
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
    fixture.world_mut().spawn(PageMetadata {
        title: "History".into(),
        url: "vmux://history/".into(),
        icon: PageIcon::Favicon("vmux://history/assets/favicons/history.svg".into()),
        bg_color: None,
    });

    fixture.update();

    let metadata = fixture.world().get::<PageMetadata>(bookmark).unwrap();
    assert_eq!(metadata.title, "History");
    assert_eq!(
        metadata.icon,
        PageIcon::Favicon("vmux://history/assets/favicons/history.svg".into())
    );
}

#[test]
fn manifest_fills_seeded_internal_bookmark_metadata() {
    let mut fixture = BookmarkFixture::new();
    let bookmark = fixture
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
    fixture.world_mut().spawn(PageManifest {
        route: "vmux://simulator/",
        url: "vmux://simulator/",
        asset_host: "simulator",
        owns_subtree: true,
        title: "Simulator",
        title_message_id: None,
        replaces_command: None,
        keywords: &[],
        icon: Some(BuiltinIcon::Smartphone),
        command_bar: true,
        startup: false,
        reports_title: false,
        placement: PagePlacement::DEFAULT,
    });

    fixture.update();

    let metadata = fixture.world().get::<PageMetadata>(bookmark).unwrap();
    assert_eq!(metadata.title, "Simulator");
    assert_eq!(metadata.icon, PageIcon::Builtin(BuiltinIcon::Smartphone));
}

#[test]
fn live_page_without_an_icon_keeps_the_bookmark_stable_while_loading() {
    let mut fixture = BookmarkFixture::new();
    let bookmark = fixture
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
    fixture.world_mut().spawn(PageMetadata {
        title: "A".into(),
        url: "https://a.test".into(),
        icon: PageIcon::None,
        bg_color: None,
    });

    fixture.update();

    assert_eq!(
        fixture.world().get::<PageMetadata>(bookmark).unwrap().icon,
        PageIcon::Favicon("https://old.test/icon.png".into())
    );
}

#[test]
fn toggle_for_url_is_idempotent_add_then_remove() {
    let mut fixture = BookmarkFixture::new();
    let op = || ToggleForUrlRequest {
        metadata: metadata("A"),
    };
    fixture.send(op());
    assert_eq!(fixture.count::<With<Bookmark>>(), 1);
    fixture.send(op());
    assert_eq!(fixture.count::<With<Bookmark>>(), 0);
}

#[test]
fn remove_despawns_by_uuid() {
    let mut fixture = BookmarkFixture::new();
    fixture.send(AddRequest {
        metadata: metadata("A"),
        folder: None,
    });
    let uuid = fixture.bookmark_uuid();
    fixture.send(RemoveRequest { uuid });
    assert_eq!(fixture.count::<With<Bookmark>>(), 0);
}

#[test]
fn remove_bookmark_keeps_pin() {
    let mut fixture = BookmarkFixture::new();
    fixture.send(PinUrlRequest {
        metadata: metadata("A"),
    });
    let uuid = fixture.pin_uuid();
    fixture.send(ToggleForUrlRequest {
        metadata: metadata("A"),
    });
    fixture.send(RemoveRequest { uuid });
    assert_eq!(fixture.count::<With<Bookmark>>(), 0);
    assert_eq!(fixture.count::<With<Pin>>(), 1);
}

#[test]
fn add_into_folder_sets_childof() {
    let mut fixture = BookmarkFixture::new();
    fixture.send(CreateFolderRequest {
        name: "PRs".into(),
        parent: None,
    });
    let fid = fixture.folder_uuid();
    fixture.send(AddRequest {
        metadata: metadata("A"),
        folder: Some(fid),
    });
    assert_eq!(fixture.count::<(With<Bookmark>, With<ChildOf>)>(), 1);
}

#[test]
fn folders_can_be_nested() {
    let mut fixture = BookmarkFixture::new();
    fixture.send(CreateFolderRequest {
        name: "Work".into(),
        parent: None,
    });
    let (parent, parent_uuid) = fixture.folder_named("Work");
    fixture.send(CreateFolderRequest {
        name: "PRs".into(),
        parent: Some(parent_uuid),
    });
    let (child, _) = fixture.folder_named("PRs");
    assert_eq!(fixture.world().get::<ChildOf>(child).unwrap().get(), parent);
}

#[test]
fn moving_folder_rejects_descendant_cycle() {
    let mut fixture = BookmarkFixture::new();
    fixture.send(CreateFolderRequest {
        name: "Work".into(),
        parent: None,
    });
    let (parent, parent_uuid) = fixture.folder_named("Work");
    fixture.send(CreateFolderRequest {
        name: "PRs".into(),
        parent: Some(parent_uuid.clone()),
    });
    let (_, child_uuid) = fixture.folder_named("PRs");
    fixture.send(MoveFolderRequest {
        uuid: parent_uuid,
        parent: Some(child_uuid),
    });
    assert!(fixture.world().get::<ChildOf>(parent).is_none());
}

#[test]
fn removing_nested_folder_reparents_children_to_parent() {
    let mut fixture = BookmarkFixture::new();
    fixture.send(CreateFolderRequest {
        name: "Work".into(),
        parent: None,
    });
    let (parent, parent_uuid) = fixture.folder_named("Work");
    fixture.send(CreateFolderRequest {
        name: "PRs".into(),
        parent: Some(parent_uuid),
    });
    let (_, child_uuid) = fixture.folder_named("PRs");
    fixture.send(AddRequest {
        metadata: metadata("A"),
        folder: Some(child_uuid.clone()),
    });
    fixture.send(RemoveFolderRequest { uuid: child_uuid });
    let world = fixture.world_mut();
    let bookmark = world
        .query_filtered::<Entity, With<Bookmark>>()
        .single(world)
        .unwrap();
    assert_eq!(
        fixture.world().get::<ChildOf>(bookmark).unwrap().get(),
        parent
    );
}

#[test]
fn add_existing_bookmark_moves_it_into_folder() {
    let mut fixture = BookmarkFixture::new();
    fixture.send(AddRequest {
        metadata: metadata("A"),
        folder: None,
    });
    fixture.send(CreateFolderRequest {
        name: "PRs".into(),
        parent: None,
    });
    let fid = fixture.folder_uuid();
    fixture.send(AddRequest {
        metadata: metadata("A updated"),
        folder: Some(fid),
    });
    assert_eq!(fixture.count::<With<Bookmark>>(), 1);
    assert_eq!(fixture.count::<(With<Bookmark>, With<ChildOf>)>(), 1);
    assert_eq!(fixture.bookmark_title(), "A updated");
}

#[test]
fn add_existing_bookmark_without_folder_preserves_parent() {
    let mut fixture = BookmarkFixture::new();
    fixture.send(CreateFolderRequest {
        name: "PRs".into(),
        parent: None,
    });
    let fid = fixture.folder_uuid();
    fixture.send(AddRequest {
        metadata: metadata("A"),
        folder: Some(fid),
    });
    fixture.send(AddRequest {
        metadata: metadata("A updated"),
        folder: None,
    });
    assert_eq!(fixture.count::<(With<Bookmark>, With<ChildOf>)>(), 1);
}

#[test]
fn rename_updates_bookmark_title() {
    let mut fixture = BookmarkFixture::new();
    fixture.send(AddRequest {
        metadata: metadata("A"),
        folder: None,
    });
    let uuid = fixture.bookmark_uuid();
    fixture.send(RenameRequest {
        uuid,
        name: "  Renamed  ".into(),
    });
    assert_eq!(fixture.bookmark_title(), "Renamed");
}

#[test]
fn move_reparents_bookmark_and_returns_it_to_root() {
    let mut fixture = BookmarkFixture::new();
    fixture.send(CreateFolderRequest {
        name: "PRs".into(),
        parent: None,
    });
    let fid = fixture.folder_uuid();
    fixture.send(AddRequest {
        metadata: metadata("A"),
        folder: None,
    });
    let uuid = fixture.bookmark_uuid();
    fixture.send(MoveRequest {
        uuid: uuid.clone(),
        folder: Some(fid),
    });
    assert_eq!(fixture.count::<(With<Bookmark>, With<ChildOf>)>(), 1);
    fixture.send(MoveRequest { uuid, folder: None });
    assert_eq!(fixture.count::<(With<Bookmark>, Without<ChildOf>)>(), 1);
}

#[test]
fn remove_folder_reparents_children_to_top_level() {
    let mut fixture = BookmarkFixture::new();
    fixture.send(CreateFolderRequest {
        name: "PRs".into(),
        parent: None,
    });
    let fid = fixture.folder_uuid();
    fixture.send(AddRequest {
        metadata: metadata("A"),
        folder: Some(fid.clone()),
    });
    fixture.send(RemoveFolderRequest { uuid: fid });
    assert_eq!(fixture.count::<With<Folder>>(), 0);
    assert_eq!(fixture.count::<(With<Bookmark>, Without<ChildOf>)>(), 1);
}

#[test]
fn toggle_folder_adds_then_removes_collapsed() {
    let mut fixture = BookmarkFixture::new();
    fixture.send(CreateFolderRequest {
        name: "PRs".into(),
        parent: None,
    });
    let fid = fixture.folder_uuid();
    fixture.send(ToggleFolderRequest { uuid: fid.clone() });
    assert_eq!(fixture.count::<With<Collapsed>>(), 1);
    fixture.send(ToggleFolderRequest { uuid: fid });
    assert_eq!(fixture.count::<With<Collapsed>>(), 0);
}

#[test]
fn pin_keeps_bookmark_in_its_folder() {
    let mut fixture = BookmarkFixture::new();
    fixture.send(CreateFolderRequest {
        name: "PRs".into(),
        parent: None,
    });
    let folder = fixture.folder_uuid();
    fixture.send(AddRequest {
        metadata: metadata("A"),
        folder: Some(folder),
    });
    let uuid = fixture.bookmark_uuid();
    fixture.send(PinRequest { uuid: uuid.clone() });
    assert_eq!(fixture.count::<With<Pin>>(), 1);
    assert_eq!(
        fixture.count::<(With<Bookmark>, With<Pin>, With<ChildOf>)>(),
        1
    );
    fixture.send(UnpinRequest { uuid });
    assert_eq!(
        fixture.count::<(With<Bookmark>, Without<Pin>, With<ChildOf>)>(),
        1
    );
}

#[test]
fn pin_url_promotes_existing_bookmark_without_duplication() {
    let mut fixture = BookmarkFixture::new();
    fixture.send(CreateFolderRequest {
        name: "PRs".into(),
        parent: None,
    });
    let folder = fixture.folder_uuid();
    fixture.send(AddRequest {
        metadata: metadata("A"),
        folder: Some(folder),
    });
    fixture.send(PinUrlRequest {
        metadata: metadata("A"),
    });
    assert_eq!(fixture.count::<With<Bookmark>>(), 1);
    assert_eq!(fixture.count::<With<Pin>>(), 1);
    assert_eq!(
        fixture.count::<(With<Bookmark>, With<Pin>, With<ChildOf>)>(),
        1
    );
}

#[test]
fn toggle_bookmark_on_pin_reuses_the_pin_entity() {
    let mut fixture = BookmarkFixture::new();
    fixture.send(PinUrlRequest {
        metadata: metadata("A"),
    });
    fixture.send(ToggleForUrlRequest {
        metadata: metadata("A"),
    });
    assert_eq!(fixture.count::<With<PageMetadata>>(), 1);
    assert_eq!(fixture.count::<With<Bookmark>>(), 1);
    assert_eq!(fixture.count::<With<Pin>>(), 1);
    fixture.send(ToggleForUrlRequest {
        metadata: metadata("A"),
    });
    assert_eq!(fixture.count::<With<PageMetadata>>(), 1);
    assert_eq!(fixture.count::<With<Bookmark>>(), 0);
    assert_eq!(fixture.count::<With<Pin>>(), 1);
}

#[test]
fn move_pin_adds_it_to_a_folder_without_unpinning() {
    let mut fixture = BookmarkFixture::new();
    fixture.send(PinUrlRequest {
        metadata: metadata("A"),
    });
    fixture.send(CreateFolderRequest {
        name: "PRs".into(),
        parent: None,
    });
    let folder = fixture.folder_uuid();
    let uuid = fixture.pin_uuid();
    fixture.send(MovePinRequest {
        uuid,
        folder: Some(folder),
    });
    assert_eq!(fixture.count::<With<Pin>>(), 1);
    assert_eq!(
        fixture.count::<(With<Bookmark>, With<Pin>, With<ChildOf>)>(),
        1
    );
}
