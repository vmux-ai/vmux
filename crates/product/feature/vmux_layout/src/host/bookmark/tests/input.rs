use bevy::prelude::*;
use vmux_api::bookmark::{
    BookmarkAddRequest as BookmarkAddUiRequest, BookmarkContextMenuRequest, BookmarkDropRequest,
    BookmarkDropSource, BookmarkDropTarget, BookmarkOpenRequest,
    BookmarkRemoveRequest as BookmarkRemoveUiRequest, BookmarkTextInputRequest,
};
use vmux_ecs::{Bookmark, PageMetadata, UiEvent, Uuid};
use vmux_feature::manifest::FeaturePlugin;

use crate::host::stack::{OpenPolicy, OpenRequest};

use super::super::input::InputPlugin;
use super::super::request::BookmarkToggleActiveRequest;
use super::super::{
    AddRequest, BookmarkContextMenuActive, BookmarkPlugin, BookmarkTextInputActive,
    MoveFolderRequest, MovePinRequest, MoveRequest, ReorderPinRequest,
};
use super::metadata;

#[test]
fn ui_addition_and_legacy_agent_removal_share_the_canonical_messages() {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, crate::LayoutContractPlugin, BookmarkPlugin));
    let webview = app.world_mut().spawn_empty().id();
    app.world_mut().write_message(BookmarkAddUiRequest {
        metadata: PageMetadata {
            url: "https://untouched.test".into(),
            title: "Untouched".into(),
            ..default()
        },
        folder: None,
    });
    app.world_mut().trigger(UiEvent {
        page: webview,
        payload: BookmarkAddUiRequest {
            metadata: PageMetadata {
                url: "https://saved.test".into(),
                title: "Saved".into(),
                ..default()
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
    app.world_mut()
        .write_message(legacy.decode::<BookmarkRemoveUiRequest>().unwrap().unwrap());
    app.update();
    let world = app.world_mut();
    let remaining = world
        .query_filtered::<&PageMetadata, With<Bookmark>>()
        .single(world)
        .unwrap();
    assert_eq!(remaining.url, "https://untouched.test");
}

#[test]
fn command_id_dispatches_the_typed_bookmark_request() {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        FeaturePlugin::<crate::Feature>::default(),
        vmux_command::CommandRuntimePlugin,
    ))
    .add_message::<BookmarkToggleActiveRequest>();
    let caller = app.world_mut().spawn_empty().id();
    app.world_mut()
        .resource_mut::<Messages<vmux_command::CommandInvocation>>()
        .write(vmux_command::CommandInvocation::new(
            caller,
            "bookmark_toggle_active",
        ));

    app.update();

    let request_count = app
        .world_mut()
        .resource_mut::<Messages<BookmarkToggleActiveRequest>>()
        .drain()
        .count();
    assert_eq!(request_count, 1);
}

#[test]
fn open_event_focuses_an_existing_page_or_opens_a_stack() {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, crate::LayoutContractPlugin, InputPlugin))
        .add_message::<OpenRequest>();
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
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, crate::LayoutContractPlugin, InputPlugin))
        .add_message::<OpenRequest>();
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
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, crate::LayoutContractPlugin, InputPlugin))
        .add_message::<OpenRequest>();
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
        .resource_mut::<Messages<crate::NewTabRequest>>()
        .drain()
        .collect::<Vec<_>>();
    assert_eq!(tabs.len(), 1);
    assert_eq!(tabs[0].url, "https://example.com");
    assert!(app.world().resource::<Messages<OpenRequest>>().is_empty());
}

#[test]
fn drop_event_routes_domain_requests() {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, crate::LayoutContractPlugin, InputPlugin));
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
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, crate::LayoutContractPlugin, InputPlugin));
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
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, crate::LayoutContractPlugin, InputPlugin));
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
