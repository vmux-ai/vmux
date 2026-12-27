use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::bookmark::{
    BookmarkAddRequest as BookmarkAddUiRequest, BookmarkContextMenuRequest, BookmarkDropRequest,
    BookmarkDropSource, BookmarkDropTarget, BookmarkOpenRequest,
    BookmarkRemoveRequest as BookmarkRemoveUiRequest, BookmarkTextInputRequest,
};
use vmux_ecs::{Bookmark, NewTabRequest, OpenPolicy, OpenRequest, PageMetadata, UiEvent, Uuid};
use vmux_feature::manifest::FeaturePlugin;

use super::super::input::InputPlugin;
use super::super::{
    AddRequest, BookmarkContextMenuActive, BookmarkTextInputActive, CreateFolderRequest,
    MoveFolderRequest, MovePinRequest, MoveRequest, PinRequest, PinUrlRequest, RemoveFolderRequest,
    RemoveRequest, RenameFolderRequest, RenameRequest, ReorderPinRequest, ShowBookmarkMenuRequest,
    ToggleFolderRequest, UnpinRequest,
};
use super::{metadata, test_app};

fn input_app() -> App {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        vmux_ecs::UiIpcPlugin,
        InputPlugin,
    ))
    .add_message::<AddRequest>()
    .add_message::<RemoveRequest>()
    .add_message::<CreateFolderRequest>()
    .add_message::<MoveFolderRequest>()
    .add_message::<MovePinRequest>()
    .add_message::<MoveRequest>()
    .add_message::<PinRequest>()
    .add_message::<PinUrlRequest>()
    .add_message::<RemoveFolderRequest>()
    .add_message::<RenameFolderRequest>()
    .add_message::<RenameRequest>()
    .add_message::<ReorderPinRequest>()
    .add_message::<ShowBookmarkMenuRequest>()
    .add_message::<ToggleFolderRequest>()
    .add_message::<UnpinRequest>()
    .add_message::<NewTabRequest>()
    .add_message::<OpenRequest>();
    app
}

#[test]
fn ui_addition_and_legacy_agent_removal_share_the_canonical_messages() {
    let mut app = test_app();
    let webview = app.world_mut().spawn_empty().id();
    app.world_mut().write_message(BookmarkAddUiRequest {
        metadata: PageMetadata {
            url: "https://untouched.test".into(),
            title: "Untouched".into(),
            ..Default::default()
        },
        folder: None,
    });
    app.world_mut().trigger(UiEvent {
        page: webview,
        payload: BookmarkAddUiRequest {
            metadata: PageMetadata {
                url: "https://saved.test".into(),
                title: "Saved".into(),
                ..Default::default()
            },
            folder: None,
        },
    });
    app.update();
    let world = app.world_mut();
    let mut saved = None;
    for (uuid, metadata) in world
        .query_filtered::<(&Uuid, &PageMetadata), With<Bookmark>>()
        .iter(world)
    {
        if metadata.url == "https://saved.test" {
            saved = Some(uuid.0.clone());
        }
    }
    let legacy = vmux_api::protocol::AgentRequest {
        id: "remove@1".into(),
        body: format!(r#"{{"uuid":"{}"}}"#, saved.unwrap()).into_bytes(),
    };
    app.world_mut().write_message(
        vmux_api::protocol::AgentPayload::<Option<BookmarkRemoveUiRequest>>::try_from(&legacy)
            .unwrap()
            .0
            .unwrap(),
    );
    app.update();
    let world = app.world_mut();
    let remaining = world
        .query_filtered::<&PageMetadata, With<Bookmark>>()
        .single(world)
        .unwrap();
    assert_eq!(remaining.url, "https://untouched.test");
}

#[test]
fn command_id_dispatches_the_typed_bookmark_folder_request() {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        vmux_feature::RegistryPlugin,
        FeaturePlugin::new(crate::Feature::MANIFEST),
        vmux_feature::command::CommandRuntimePlugin,
        vmux_feature::command::CommandMessagePlugin {
            registrations: &[CreateFolderRequest::COMMAND_MESSAGE],
        },
    ))
    .add_message::<CreateFolderRequest>();
    let caller = app.world_mut().spawn_empty().id();
    app.world_mut()
        .resource_mut::<Messages<vmux_feature::command::CommandInvocation>>()
        .write(vmux_feature::command::CommandInvocation::new(
            caller,
            "bookmark_new_folder",
        ));

    app.update();

    let request_count = app
        .world_mut()
        .resource_mut::<Messages<CreateFolderRequest>>()
        .drain()
        .count();
    assert_eq!(request_count, 1);
}

#[test]
fn open_event_focuses_an_existing_page_or_opens_a_stack() {
    let mut app = input_app();
    let webview = app.world_mut().spawn_empty().id();
    app.world_mut().trigger(UiEvent::<BookmarkOpenRequest> {
        page: webview,
        payload: BookmarkOpenRequest {
            url: "https://a.test".into(),
            force_new: false,
            open: None,
        },
    });
    let requests: Vec<_> = app
        .world_mut()
        .resource_mut::<Messages<OpenRequest>>()
        .drain()
        .collect();
    assert_eq!(
        requests,
        vec![OpenRequest {
            url: Some("https://a.test".into()),
            policy: OpenPolicy::FocusReusable,
        }]
    );
}

#[test]
fn modified_open_event_always_requests_a_new_stack() {
    let mut app = input_app();
    let webview = app.world_mut().spawn_empty().id();
    app.world_mut().trigger(UiEvent::<BookmarkOpenRequest> {
        page: webview,
        payload: BookmarkOpenRequest {
            url: "https://a.test".into(),
            force_new: true,
            open: None,
        },
    });
    let requests: Vec<_> = app
        .world_mut()
        .resource_mut::<Messages<OpenRequest>>()
        .drain()
        .collect();
    assert_eq!(
        requests,
        vec![OpenRequest {
            url: Some("https://a.test".into()),
            policy: OpenPolicy::NewStack,
        }]
    );
}

#[test]
fn modified_bookmark_open_requests_a_tab_instead_of_reusing_a_stack() {
    let mut app = input_app();
    let owner = app.world_mut().spawn_empty().id();
    app.world_mut().trigger(UiEvent {
        page: owner,
        payload: BookmarkOpenRequest {
            url: "https://example.com".into(),
            open: Some(vmux_api::open_target::OpenTarget::InNewTab),
            force_new: false,
        },
    });
    let tabs = app
        .world_mut()
        .resource_mut::<Messages<NewTabRequest>>()
        .drain()
        .collect::<Vec<_>>();
    assert_eq!(tabs.len(), 1);
    assert_eq!(tabs[0].url, "https://example.com");
    assert!(app.world().resource::<Messages<OpenRequest>>().is_empty());
}

#[test]
fn drop_event_routes_domain_requests() {
    let mut app = input_app();
    let webview = app.world_mut().spawn_empty().id();
    for payload in [
        BookmarkDropRequest {
            source: BookmarkDropSource::Page {
                metadata: metadata("Page"),
            },
            target: BookmarkDropTarget::Folder {
                uuid: "folder".into(),
            },
        },
        BookmarkDropRequest {
            source: BookmarkDropSource::Bookmark {
                uuid: "bookmark".into(),
            },
            target: BookmarkDropTarget::Root,
        },
        BookmarkDropRequest {
            source: BookmarkDropSource::Pin { uuid: "pin".into() },
            target: BookmarkDropTarget::Folder {
                uuid: "folder".into(),
            },
        },
        BookmarkDropRequest {
            source: BookmarkDropSource::Pin { uuid: "pin".into() },
            target: BookmarkDropTarget::Pin {
                uuid: "target".into(),
            },
        },
        BookmarkDropRequest {
            source: BookmarkDropSource::Folder {
                uuid: "folder".into(),
            },
            target: BookmarkDropTarget::Folder {
                uuid: "parent".into(),
            },
        },
    ] {
        app.world_mut().trigger(UiEvent {
            page: webview,
            payload,
        });
    }
    assert_eq!(
        app.world_mut()
            .resource_mut::<Messages<AddRequest>>()
            .drain()
            .collect::<Vec<_>>(),
        [AddRequest {
            metadata: metadata("Page"),
            folder: Some("folder".into()),
        }]
    );
    assert_eq!(
        app.world_mut()
            .resource_mut::<Messages<MoveRequest>>()
            .drain()
            .collect::<Vec<_>>(),
        [MoveRequest {
            uuid: "bookmark".into(),
            folder: None,
        }]
    );
    assert_eq!(
        app.world_mut()
            .resource_mut::<Messages<MovePinRequest>>()
            .drain()
            .collect::<Vec<_>>(),
        [MovePinRequest {
            uuid: "pin".into(),
            folder: Some("folder".into()),
        }]
    );
    assert_eq!(
        app.world_mut()
            .resource_mut::<Messages<ReorderPinRequest>>()
            .drain()
            .collect::<Vec<_>>(),
        [ReorderPinRequest {
            uuid: "pin".into(),
            target_uuid: "target".into(),
        }]
    );
    assert_eq!(
        app.world_mut()
            .resource_mut::<Messages<MoveFolderRequest>>()
            .drain()
            .collect::<Vec<_>>(),
        [MoveFolderRequest {
            uuid: "folder".into(),
            parent: Some("parent".into()),
        }]
    );
}

#[test]
fn text_input_event_toggles_layout_keyboard_marker() {
    let mut app = input_app();
    let webview = app.world_mut().spawn_empty().id();
    app.world_mut()
        .trigger(UiEvent::<BookmarkTextInputRequest> {
            page: webview,
            payload: BookmarkTextInputRequest { active: true },
        });
    app.update();
    assert!(
        app.world()
            .entity(webview)
            .contains::<BookmarkTextInputActive>()
    );
    app.world_mut()
        .trigger(UiEvent::<BookmarkTextInputRequest> {
            page: webview,
            payload: BookmarkTextInputRequest { active: false },
        });
    app.update();
    assert!(
        !app.world()
            .entity(webview)
            .contains::<BookmarkTextInputActive>()
    );
}

#[test]
fn context_menu_event_toggles_layout_pointer_marker() {
    let mut app = input_app();
    let webview = app.world_mut().spawn_empty().id();
    app.world_mut()
        .trigger(UiEvent::<BookmarkContextMenuRequest> {
            page: webview,
            payload: BookmarkContextMenuRequest { active: true },
        });
    app.update();
    assert!(
        app.world()
            .entity(webview)
            .contains::<BookmarkContextMenuActive>()
    );
    app.world_mut()
        .trigger(UiEvent::<BookmarkContextMenuRequest> {
            page: webview,
            payload: BookmarkContextMenuRequest { active: false },
        });
    app.update();
    assert!(
        !app.world()
            .entity(webview)
            .contains::<BookmarkContextMenuActive>()
    );
}
