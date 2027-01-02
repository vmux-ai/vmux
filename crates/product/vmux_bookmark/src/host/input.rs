use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::Commands;
use vmux_api::bookmark::{
    BookmarkContextMenuRequest, BookmarkDropRequest, BookmarkDropSource, BookmarkDropTarget,
    BookmarkFolderCreateRequest as BookmarkFolderCreateUiRequest,
    BookmarkFolderRenameRequest as BookmarkFolderRenameUiRequest, BookmarkMenuEntryRequest,
    BookmarkMenuFolderRequest, BookmarkMenuPinRequest, BookmarkMenuRootRequest,
    BookmarkOpenRequest, BookmarkTextInputRequest,
};
use vmux_api::open_target::OpenTarget;
use vmux_contract::workspace::ProjectContextOpenRequest;
use vmux_contract::{NewTabRequest, OpenPolicy, OpenRequest};
use vmux_ecs::{UiEvent, UiEventPlugin, UiIpcEventPlugin, UiIpcSet};
use vmux_path::{NavigationAnalysis, NavigationText};

use super::entry::BookmarkUrlCheck;
use super::request::{
    BookmarkContextMenuActive, BookmarkMenuTarget, BookmarkTextInputActive,
    BookmarkToggleActiveRequest, CreateFolderRequest, MoveFolderRequest, MovePinRequest,
    MoveRequest, PinRequest, PinUrlRequest, RemoveFolderRequest, RenameFolderRequest,
    RenameRequest, ReorderPinRequest, ShowBookmarkMenuRequest, ToggleFolderRequest, UnpinRequest,
};
use super::{AddRequest, RemoveRequest};

pub(super) struct InputPlugin;

impl Plugin for InputPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            UiEventPlugin::<BookmarkToggleActiveRequest>::default(),
            UiEventPlugin::<AddRequest>::default(),
            UiEventPlugin::<PinUrlRequest>::default(),
            UiEventPlugin::<RemoveRequest>::default(),
            UiEventPlugin::<RenameRequest>::default(),
            UiEventPlugin::<MoveRequest>::default(),
            UiEventPlugin::<PinRequest>::default(),
            UiEventPlugin::<UnpinRequest>::default(),
            UiEventPlugin::<ToggleFolderRequest>::default(),
            UiEventPlugin::<MoveFolderRequest>::default(),
            UiEventPlugin::<RemoveFolderRequest>::default(),
            UiEventPlugin::<BookmarkTextInputRequest>::default(),
            UiEventPlugin::<BookmarkContextMenuRequest>::default(),
        ))
        .add_plugins(UiIpcEventPlugin::<(
            BookmarkMenuRootRequest,
            BookmarkMenuPinRequest,
            BookmarkMenuEntryRequest,
            BookmarkMenuFolderRequest,
            BookmarkOpenRequest,
            BookmarkFolderCreateUiRequest,
            BookmarkFolderRenameUiRequest,
            BookmarkDropRequest,
        )>::default())
        .add_systems(
            Update,
            (track_text, open_context_menu).after(UiIpcSet::Dispatch),
        )
        .add_observer(request_menu::<BookmarkMenuRootRequest>)
        .add_observer(request_menu::<BookmarkMenuPinRequest>)
        .add_observer(request_menu::<BookmarkMenuEntryRequest>)
        .add_observer(request_menu::<BookmarkMenuFolderRequest>)
        .add_observer(request_open)
        .add_observer(create_folder)
        .add_observer(rename_folder)
        .add_observer(request_drop);
    }
}

fn open_context_menu(
    mut events: PopulatedMessageReader<UiEvent<BookmarkContextMenuRequest>>,
    mut commands: Commands,
) {
    for event in events.read() {
        let Ok(mut webview) = commands.get_entity(event.page) else {
            continue;
        };
        if event.payload.active {
            webview.insert(BookmarkContextMenuActive);
        } else {
            webview.remove::<BookmarkContextMenuActive>();
        }
    }
}

fn track_text(
    mut events: PopulatedMessageReader<UiEvent<BookmarkTextInputRequest>>,
    mut commands: Commands,
) {
    for event in events.read() {
        let Ok(mut webview) = commands.get_entity(event.page) else {
            continue;
        };
        if event.payload.active {
            webview.insert(BookmarkTextInputActive);
        } else {
            webview.remove::<BookmarkTextInputActive>();
        }
    }
}

fn request_open(
    trigger: On<UiEvent<BookmarkOpenRequest>>,
    mut requests: MessageWriter<OpenRequest>,
    mut tabs: MessageWriter<NewTabRequest>,
    mut commands: Commands,
) {
    let url = NavigationAnalysis::from(NavigationText(&trigger.event().payload.url))
        .native_root
        .unwrap_or(&trigger.event().payload.url)
        .to_string();
    if !BookmarkUrlCheck::from(url.as_str()).0 {
        return;
    }
    let force_new = trigger.event().payload.force_new;
    if url.trim_end_matches('/') == "vmux://projects" {
        commands.trigger(ProjectContextOpenRequest {
            force_new,
            open: trigger.event().payload.open,
        });
        return;
    }
    if trigger.event().payload.open == Some(OpenTarget::InNewTab) {
        tabs.write(NewTabRequest {
            url,
            pending_prompt: None,
        });
        return;
    }
    requests.write(OpenRequest {
        url: Some(url),
        policy: if force_new {
            OpenPolicy::NewStack
        } else {
            OpenPolicy::FocusReusable
        },
    });
}

fn request_menu<R>(trigger: On<UiEvent<R>>, mut menu_req: MessageWriter<ShowBookmarkMenuRequest>)
where
    R: Clone + Send + Sync + 'static,
    BookmarkMenuTarget: From<R>,
{
    menu_req.write(ShowBookmarkMenuRequest {
        webview: trigger.event_target(),
        target: trigger.event().payload.clone().into(),
    });
}

fn request_drop(
    trigger: On<UiEvent<BookmarkDropRequest>>,
    mut add_requests: MessageWriter<AddRequest>,
    mut move_requests: MessageWriter<MoveRequest>,
    mut move_pin_requests: MessageWriter<MovePinRequest>,
    mut reorder_pin_requests: MessageWriter<ReorderPinRequest>,
    mut move_folder_requests: MessageWriter<MoveFolderRequest>,
) {
    let request = &trigger.event().payload;
    match (&request.source, &request.target) {
        (BookmarkDropSource::Page { metadata }, BookmarkDropTarget::Root) => {
            add_requests.write(AddRequest {
                metadata: metadata.clone(),
                folder: None,
            });
        }
        (BookmarkDropSource::Page { metadata }, BookmarkDropTarget::Folder { uuid: folder }) => {
            add_requests.write(AddRequest {
                metadata: metadata.clone(),
                folder: Some(folder.clone()),
            });
        }
        (BookmarkDropSource::Bookmark { uuid }, BookmarkDropTarget::Root) => {
            move_requests.write(MoveRequest {
                uuid: uuid.clone(),
                folder: None,
            });
        }
        (BookmarkDropSource::Bookmark { uuid }, BookmarkDropTarget::Folder { uuid: folder }) => {
            move_requests.write(MoveRequest {
                uuid: uuid.clone(),
                folder: Some(folder.clone()),
            });
        }
        (BookmarkDropSource::Pin { uuid }, BookmarkDropTarget::Root) => {
            move_pin_requests.write(MovePinRequest {
                uuid: uuid.clone(),
                folder: None,
            });
        }
        (BookmarkDropSource::Pin { uuid }, BookmarkDropTarget::Folder { uuid: folder }) => {
            move_pin_requests.write(MovePinRequest {
                uuid: uuid.clone(),
                folder: Some(folder.clone()),
            });
        }
        (BookmarkDropSource::Pin { uuid }, BookmarkDropTarget::Pin { uuid: target_uuid })
            if uuid != target_uuid =>
        {
            reorder_pin_requests.write(ReorderPinRequest {
                uuid: uuid.clone(),
                target_uuid: target_uuid.clone(),
            });
        }
        (BookmarkDropSource::Folder { uuid }, BookmarkDropTarget::Root) => {
            move_folder_requests.write(MoveFolderRequest {
                uuid: uuid.clone(),
                parent: None,
            });
        }
        (BookmarkDropSource::Folder { uuid }, BookmarkDropTarget::Folder { uuid: parent })
            if uuid != parent =>
        {
            move_folder_requests.write(MoveFolderRequest {
                uuid: uuid.clone(),
                parent: Some(parent.clone()),
            });
        }
        _ => {}
    }
}

fn create_folder(
    trigger: On<UiEvent<BookmarkFolderCreateUiRequest>>,
    mut requests: MessageWriter<CreateFolderRequest>,
) {
    let name = trigger.event().payload.name.trim();
    if name.is_empty() {
        return;
    }
    requests.write(CreateFolderRequest {
        name: name.to_string(),
        parent: trigger.event().payload.parent.clone(),
    });
}

fn rename_folder(
    trigger: On<UiEvent<BookmarkFolderRenameUiRequest>>,
    mut rename_requests: MessageWriter<RenameFolderRequest>,
    mut remove_requests: MessageWriter<RemoveFolderRequest>,
) {
    let request = &trigger.event().payload;
    let name = request.name.trim();
    if name.is_empty() {
        remove_requests.write(RemoveFolderRequest {
            uuid: request.uuid.clone(),
        });
        return;
    }
    rename_requests.write(RenameFolderRequest {
        uuid: request.uuid.clone(),
        name: name.to_string(),
    });
}
