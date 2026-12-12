use bevy::ecs::system::Commands;
use bevy::prelude::*;
use vmux_api::bookmark::{
    BookmarkAddRequest as BookmarkAddUiRequest, BookmarkContextMenuRequest, BookmarkDropRequest,
    BookmarkDropSource, BookmarkDropTarget,
    BookmarkFolderCreateRequest as BookmarkFolderCreateUiRequest,
    BookmarkFolderMoveRequest as BookmarkFolderMoveUiRequest,
    BookmarkFolderRemoveRequest as BookmarkFolderRemoveUiRequest,
    BookmarkFolderRenameRequest as BookmarkFolderRenameUiRequest,
    BookmarkFolderToggleRequest as BookmarkFolderToggleUiRequest, BookmarkMenuEntryRequest,
    BookmarkMenuFolderRequest, BookmarkMenuPinRequest, BookmarkMenuRootRequest,
    BookmarkMoveRequest as BookmarkMoveUiRequest, BookmarkOpenRequest,
    BookmarkPinRequest as BookmarkPinUiRequest, BookmarkPinUrlRequest as BookmarkPinUrlUiRequest,
    BookmarkRemoveRequest as BookmarkRemoveUiRequest,
    BookmarkRenameRequest as BookmarkRenameUiRequest, BookmarkTextInputRequest,
    BookmarkToggleRequest, BookmarkUnpinRequest as BookmarkUnpinUiRequest,
};
use vmux_ecs::{UiEvent, UiIpcEventPlugin};

use super::super::stack::{OpenPolicy, OpenRequest};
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
        app.add_message::<BookmarkToggleActiveRequest>()
            .add_plugins(UiIpcEventPlugin::<(
                BookmarkToggleRequest,
                BookmarkMenuRootRequest,
                BookmarkMenuPinRequest,
                BookmarkMenuEntryRequest,
                BookmarkMenuFolderRequest,
                BookmarkOpenRequest,
                BookmarkAddUiRequest,
                BookmarkPinUrlUiRequest,
                BookmarkRemoveUiRequest,
                BookmarkRenameUiRequest,
                BookmarkMoveUiRequest,
            )>::default())
            .add_plugins((
                UiIpcEventPlugin::<(
                    BookmarkPinUiRequest,
                    BookmarkUnpinUiRequest,
                    BookmarkFolderToggleUiRequest,
                    BookmarkFolderCreateUiRequest,
                    BookmarkFolderMoveUiRequest,
                    BookmarkFolderRenameUiRequest,
                    BookmarkFolderRemoveUiRequest,
                    BookmarkTextInputRequest,
                )>::default(),
                UiIpcEventPlugin::<(BookmarkContextMenuRequest, BookmarkDropRequest)>::default(),
            ))
            .add_observer(request_toggle)
            .add_observer(request_menu::<BookmarkMenuRootRequest>)
            .add_observer(request_menu::<BookmarkMenuPinRequest>)
            .add_observer(request_menu::<BookmarkMenuEntryRequest>)
            .add_observer(request_menu::<BookmarkMenuFolderRequest>)
            .add_observer(request_open)
            .add_observer(request_add)
            .add_observer(request_pin_url)
            .add_observer(request_remove)
            .add_observer(request_rename)
            .add_observer(request_move)
            .add_observer(request_pin)
            .add_observer(request_unpin)
            .add_observer(toggle_folder)
            .add_observer(create_folder)
            .add_observer(request_folder_move)
            .add_observer(rename_folder)
            .add_observer(request_remove_folder)
            .add_observer(track_text)
            .add_observer(open_context_menu)
            .add_observer(request_drop);
    }
}

fn open_context_menu(trigger: On<UiEvent<BookmarkContextMenuRequest>>, mut commands: Commands) {
    let Ok(mut webview) = commands.get_entity(trigger.event_target()) else {
        return;
    };
    if trigger.event().payload.active {
        webview.insert(BookmarkContextMenuActive);
    } else {
        webview.remove::<BookmarkContextMenuActive>();
    }
}

fn track_text(trigger: On<UiEvent<BookmarkTextInputRequest>>, mut commands: Commands) {
    let Ok(mut webview) = commands.get_entity(trigger.event_target()) else {
        return;
    };
    if trigger.event().payload.active {
        webview.insert(BookmarkTextInputActive);
    } else {
        webview.remove::<BookmarkTextInputActive>();
    }
}

fn request_toggle(
    _trigger: On<UiEvent<BookmarkToggleRequest>>,
    mut requests: MessageWriter<BookmarkToggleActiveRequest>,
) {
    requests.write(BookmarkToggleActiveRequest);
}

fn request_open(
    trigger: On<UiEvent<BookmarkOpenRequest>>,
    mut requests: MessageWriter<OpenRequest>,
    mut tabs: MessageWriter<crate::NewTabRequest>,
    mut commands: Commands,
) {
    let url = vmux_path::NavigationText::new(&trigger.event().payload.url)
        .native_root()
        .unwrap_or(&trigger.event().payload.url)
        .to_string();
    if !super::entry::BookmarkUrlCheck(&url).is_allowed() {
        return;
    }
    let force_new = trigger.event().payload.force_new;
    if url.trim_end_matches('/') == "vmux://projects" {
        commands.trigger(vmux_ecs::workspace::ProjectContextOpenRequest {
            force_new,
            open: trigger.event().payload.open,
        });
        return;
    }
    if trigger.event().payload.open == Some(vmux_api::open_target::OpenTarget::InNewTab) {
        tabs.write(crate::NewTabRequest {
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

fn request_add(
    trigger: On<UiEvent<BookmarkAddUiRequest>>,
    mut requests: MessageWriter<AddRequest>,
) {
    requests.write(trigger.event().payload.clone());
}

fn request_pin_url(
    trigger: On<UiEvent<BookmarkPinUrlUiRequest>>,
    mut requests: MessageWriter<PinUrlRequest>,
) {
    requests.write(PinUrlRequest {
        metadata: trigger.event().payload.metadata.clone(),
    });
}

fn request_remove(
    trigger: On<UiEvent<BookmarkRemoveUiRequest>>,
    mut requests: MessageWriter<RemoveRequest>,
) {
    requests.write(trigger.event().payload.clone());
}

fn request_rename(
    trigger: On<UiEvent<BookmarkRenameUiRequest>>,
    mut requests: MessageWriter<RenameRequest>,
) {
    let name = trigger.event().payload.name.trim();
    if name.is_empty() {
        return;
    }
    requests.write(RenameRequest {
        uuid: trigger.event().payload.uuid.clone(),
        name: name.to_string(),
    });
}

fn request_move(
    trigger: On<UiEvent<BookmarkMoveUiRequest>>,
    mut requests: MessageWriter<MoveRequest>,
) {
    requests.write(MoveRequest {
        uuid: trigger.event().payload.uuid.clone(),
        folder: trigger.event().payload.folder.clone(),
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

fn request_pin(
    trigger: On<UiEvent<BookmarkPinUiRequest>>,
    mut requests: MessageWriter<PinRequest>,
) {
    requests.write(PinRequest {
        uuid: trigger.event().payload.uuid.clone(),
    });
}

fn request_unpin(
    trigger: On<UiEvent<BookmarkUnpinUiRequest>>,
    mut requests: MessageWriter<UnpinRequest>,
) {
    requests.write(UnpinRequest {
        uuid: trigger.event().payload.uuid.clone(),
    });
}

fn toggle_folder(
    trigger: On<UiEvent<BookmarkFolderToggleUiRequest>>,
    mut requests: MessageWriter<ToggleFolderRequest>,
) {
    requests.write(ToggleFolderRequest {
        uuid: trigger.event().payload.uuid.clone(),
    });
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

fn request_folder_move(
    trigger: On<UiEvent<BookmarkFolderMoveUiRequest>>,
    mut requests: MessageWriter<MoveFolderRequest>,
) {
    requests.write(MoveFolderRequest {
        uuid: trigger.event().payload.uuid.clone(),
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

fn request_remove_folder(
    trigger: On<UiEvent<BookmarkFolderRemoveUiRequest>>,
    mut requests: MessageWriter<RemoveFolderRequest>,
) {
    requests.write(RemoveFolderRequest {
        uuid: trigger.event().payload.uuid.clone(),
    });
}
