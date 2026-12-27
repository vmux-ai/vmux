use bevy_app::TaskPoolPlugin;
use bevy_ecs::prelude::*;
use vmux_api::bookmark::{
    BookmarkAddRequest as BookmarkAddUiRequest, BookmarkContextMenuRequest, BookmarkDropRequest,
    BookmarkDropSource, BookmarkDropTarget, BookmarkOpenRequest,
    BookmarkRemoveRequest as BookmarkRemoveUiRequest, BookmarkTextInputRequest,
};
use vmux_api::open_target::OpenTarget;
use vmux_api::protocol::{AgentPayload, AgentRequest};
use vmux_contract::{Bookmark, NewTabRequest, OpenPolicy, OpenRequest};
use vmux_ecs::{PageMetadata, UiEvent, Uuid};
use vmux_feature::RegistryPlugin;
use vmux_feature::command::{CommandInvocation, CommandMessagePlugin, CommandRuntimePlugin};
use vmux_feature::manifest::FeaturePlugin;
use vmux_test::{ScheduleAmbiguityPlugin, TestApp};

use super::super::input::InputPlugin;
use super::super::{
    AddRequest, BookmarkContextMenuActive, BookmarkTextInputActive, CreateFolderRequest,
    MoveFolderRequest, MovePinRequest, MoveRequest, PinRequest, PinUrlRequest, RemoveFolderRequest,
    RemoveRequest, RenameFolderRequest, RenameRequest, ReorderPinRequest, ShowBookmarkMenuRequest,
    ToggleFolderRequest, UnpinRequest,
};
use super::{BookmarkFixture, metadata};

struct InputFixture {
    app: TestApp,
    webview: Entity,
}

impl InputFixture {
    fn new() -> Self {
        let mut app = TestApp::default().with_plugins((
            ScheduleAmbiguityPlugin::IGNORE,
            TaskPoolPlugin::default(),
            bevy_time::TimePlugin,
            InputPlugin,
        ));
        app.add_message::<AddRequest>()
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
        let webview = app.world_mut().spawn_empty().id();
        Self { app, webview }
    }

    fn trigger_ui<T: Send + Sync + 'static>(&mut self, payload: T) {
        let page = self.webview;
        self.app.world_mut().trigger(UiEvent { page, payload });
    }
}

#[test]
fn ui_addition_and_legacy_agent_removal_share_the_canonical_messages() {
    let mut fixture = BookmarkFixture::new();
    let webview = fixture.world_mut().spawn_empty().id();
    fixture.world_mut().write_message(BookmarkAddUiRequest {
        metadata: PageMetadata {
            url: "https://untouched.test".into(),
            title: "Untouched".into(),
            ..Default::default()
        },
        folder: None,
    });
    fixture.world_mut().trigger(UiEvent {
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
    fixture.update();
    let world = fixture.world_mut();
    let saved = world
        .query_filtered::<(&Uuid, &PageMetadata), With<Bookmark>>()
        .iter(world)
        .find(|(_, metadata)| metadata.url == "https://saved.test")
        .map(|(uuid, _)| uuid.0.clone())
        .unwrap();
    let legacy = AgentRequest {
        id: "remove@1".into(),
        body: format!(r#"{{"uuid":"{saved}"}}"#).into_bytes(),
    };
    let remove = AgentPayload::<Option<BookmarkRemoveUiRequest>>::try_from(&legacy)
        .unwrap()
        .0
        .unwrap();
    fixture.send(remove);
    let world = fixture.world_mut();
    let remaining = world
        .query_filtered::<&PageMetadata, With<Bookmark>>()
        .single(world)
        .unwrap();
    assert_eq!(remaining.url, "https://untouched.test");
}

#[test]
fn command_id_dispatches_the_typed_bookmark_folder_request() {
    let mut app = TestApp::default().with_plugins((
        ScheduleAmbiguityPlugin::IGNORE,
        TaskPoolPlugin::default(),
        bevy_time::TimePlugin,
        RegistryPlugin,
        FeaturePlugin::new(crate::Feature::MANIFEST),
        CommandRuntimePlugin,
        CommandMessagePlugin {
            registrations: &[CreateFolderRequest::COMMAND_MESSAGE],
        },
    ));
    app.add_message::<CreateFolderRequest>();
    let caller = app.world_mut().spawn_empty().id();
    app.send(CommandInvocation::new(caller, "bookmark_new_folder"));
    assert_eq!(app.drain_messages::<CreateFolderRequest>().len(), 1);
}

#[test]
fn open_event_focuses_an_existing_page_or_opens_a_stack() {
    let mut fixture = InputFixture::new();
    fixture.trigger_ui(BookmarkOpenRequest {
        url: "https://a.test".into(),
        force_new: false,
        open: None,
    });
    assert_eq!(
        fixture.app.drain_messages::<OpenRequest>(),
        vec![OpenRequest {
            url: Some("https://a.test".into()),
            policy: OpenPolicy::FocusReusable,
        }]
    );
}

#[test]
fn modified_open_event_always_requests_a_new_stack() {
    let mut fixture = InputFixture::new();
    fixture.trigger_ui(BookmarkOpenRequest {
        url: "https://a.test".into(),
        force_new: true,
        open: None,
    });
    assert_eq!(
        fixture.app.drain_messages::<OpenRequest>(),
        vec![OpenRequest {
            url: Some("https://a.test".into()),
            policy: OpenPolicy::NewStack,
        }]
    );
}

#[test]
fn modified_bookmark_open_requests_a_tab_instead_of_reusing_a_stack() {
    let mut fixture = InputFixture::new();
    fixture.trigger_ui(BookmarkOpenRequest {
        url: "https://example.com".into(),
        open: Some(OpenTarget::InNewTab),
        force_new: false,
    });
    let tabs = fixture.app.drain_messages::<NewTabRequest>();
    assert_eq!(tabs.len(), 1);
    assert_eq!(tabs[0].url, "https://example.com");
    assert!(fixture.app.drain_messages::<OpenRequest>().is_empty());
}

#[test]
fn drop_event_routes_domain_requests() {
    let mut fixture = InputFixture::new();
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
        fixture.trigger_ui(payload);
    }
    assert_eq!(
        fixture.app.drain_messages::<AddRequest>(),
        [AddRequest {
            metadata: metadata("Page"),
            folder: Some("folder".into()),
        }]
    );
    assert_eq!(
        fixture.app.drain_messages::<MoveRequest>(),
        [MoveRequest {
            uuid: "bookmark".into(),
            folder: None,
        }]
    );
    assert_eq!(
        fixture.app.drain_messages::<MovePinRequest>(),
        [MovePinRequest {
            uuid: "pin".into(),
            folder: Some("folder".into()),
        }]
    );
    assert_eq!(
        fixture.app.drain_messages::<ReorderPinRequest>(),
        [ReorderPinRequest {
            uuid: "pin".into(),
            target_uuid: "target".into(),
        }]
    );
    assert_eq!(
        fixture.app.drain_messages::<MoveFolderRequest>(),
        [MoveFolderRequest {
            uuid: "folder".into(),
            parent: Some("parent".into()),
        }]
    );
}

#[test]
fn text_input_event_toggles_layout_keyboard_marker() {
    let mut fixture = InputFixture::new();
    fixture.trigger_ui(BookmarkTextInputRequest { active: true });
    fixture.app.update();
    assert!(
        fixture
            .app
            .world()
            .entity(fixture.webview)
            .contains::<BookmarkTextInputActive>()
    );
    fixture.trigger_ui(BookmarkTextInputRequest { active: false });
    fixture.app.update();
    assert!(
        !fixture
            .app
            .world()
            .entity(fixture.webview)
            .contains::<BookmarkTextInputActive>()
    );
}

#[test]
fn context_menu_event_toggles_layout_pointer_marker() {
    let mut fixture = InputFixture::new();
    fixture.trigger_ui(BookmarkContextMenuRequest { active: true });
    fixture.app.update();
    assert!(
        fixture
            .app
            .world()
            .entity(fixture.webview)
            .contains::<BookmarkContextMenuActive>()
    );
    fixture.trigger_ui(BookmarkContextMenuRequest { active: false });
    fixture.app.update();
    assert!(
        !fixture
            .app
            .world()
            .entity(fixture.webview)
            .contains::<BookmarkContextMenuActive>()
    );
}
