use crate::event::{
    ActiveSession, ActiveSessionState, BookmarkUiState, FeedbackUiState, HeaderState,
    LayoutGeometry, LayoutOverlayDismissEffect, PaneTreeState, ReloadEffect, SideSheetState,
    StackNavigationState, TabBoundaryState, TabListState, TabStripState, UpdateCleared,
    UpdateProgress, UpdateReady,
};
use vmux_api::bookmark::{BookmarkEditState, BookmarkMenuEffect, BookmarkStateEvent};
use vmux_api::browser::BrowserModalState;
use vmux_api::extension::{ExtensionPopupEvent, ExtensionPopupSizeEvent, ExtensionsUiState};
use vmux_api::remote::UiRemote;
use vmux_contract::event::space::{SpaceFormState, SpacesListEvent};

#[vmux_api::ui_state_patch(Default)]
pub struct LayoutUiStatePatch {
    pub layout: Option<LayoutGeometry>,
    pub stacks: Option<StackNavigationState>,
    pub tabs: Option<TabListState>,
    pub tab_strip: Option<TabStripState>,
    pub bookmarks: Option<BookmarkStateEvent>,
    pub bookmark_ui: Option<BookmarkUiState>,
    pub pane_tree: Option<PaneTreeState>,
    pub side_sheet: Option<SideSheetState>,
    pub spaces: Option<SpacesListEvent>,
    pub space_form: Option<SpaceFormState>,
    pub projects: Option<TabBoundaryState>,
    pub remote: Option<UiRemote>,
    pub extensions: Option<ExtensionsUiState>,
    pub extension_popup: Option<ExtensionPopupEvent>,
    pub extension_popup_size: Option<ExtensionPopupSizeEvent>,
    pub browser_modal: Option<BrowserModalState>,
    pub update_progress: Option<UpdateProgress>,
    pub update_ready: Option<UpdateReady>,
    pub update_cleared: Option<UpdateCleared>,
    pub bookmark_menu: Option<BookmarkMenuEffect>,
    pub bookmark_edit: Option<BookmarkEditState>,
    pub reload: Option<ReloadEffect>,
    pub overlay_dismiss: Option<LayoutOverlayDismissEffect>,
    pub active_session: Option<Box<ActiveSessionState>>,
    pub header: Option<HeaderState>,
    pub feedback: Option<FeedbackUiState>,
}

#[vmux_api::contract(Eq)]
pub enum UpdateStatus {
    Downloading {
        version: String,
        downloaded: u64,
        total: u64,
    },
    Installing {
        version: String,
    },
    Ready {
        version: String,
    },
}

#[vmux_api::ui_state(Default, patch = LayoutUiStatePatch, version = 11)]
pub struct LayoutUiState {
    pub layout: Option<LayoutGeometry>,
    pub stacks: Option<StackNavigationState>,
    pub tab_strip: Option<TabStripState>,
    pub bookmarks: BookmarkUiState,
    pub side_sheet: Option<SideSheetState>,
    pub projects: TabBoundaryState,
    pub active_session: Option<ActiveSession>,
    pub header: HeaderState,
    pub feedback: FeedbackUiState,
    pub remote: UiRemote,
    pub extensions: ExtensionsUiState,
    pub extension_popup: ExtensionPopupEvent,
    pub extension_popup_size: ExtensionPopupSizeEvent,
    pub browser_modal: BrowserModalState,
    pub update: Option<UpdateStatus>,
    pub bookmark_menu: BookmarkMenuEffect,
    pub bookmark_edit: BookmarkEditState,
    pub spaces: SpacesListEvent,
    pub space_form: SpaceFormState,
    pub reload_revision: u64,
    pub overlay_dismiss_revision: u64,
}

impl vmux_api::UiStateProjection<LayoutUiStatePatch> for LayoutUiState {
    fn apply(&mut self, patch: LayoutUiStatePatch) {
        if let Some(event) = patch.layout {
            self.layout = Some(event);
        }
        if let Some(event) = patch.stacks {
            self.stacks = Some(event);
        }
        if let Some(event) = patch.tab_strip {
            self.tab_strip = Some(event);
        }
        if let Some(event) = patch.bookmark_ui {
            self.bookmarks = event;
        }
        if let Some(event) = patch.side_sheet {
            self.side_sheet = Some(event);
        }
        if let Some(event) = patch.projects {
            self.projects = event;
        }
        if let Some(event) = patch.active_session {
            self.active_session = event.session;
        }
        if let Some(event) = patch.header {
            self.header = event;
        }
        if let Some(event) = patch.feedback {
            self.feedback = event;
        }
        if let Some(event) = patch.remote {
            self.remote = event;
        }
        if let Some(event) = patch.extensions {
            self.extensions = event;
        }
        if let Some(event) = patch.extension_popup {
            self.extension_popup = event;
        }
        if let Some(event) = patch.extension_popup_size {
            self.extension_popup_size = event;
        }
        if let Some(event) = patch.browser_modal {
            self.browser_modal = event;
        }
        if let Some(event) = patch.update_progress {
            self.update = Some(if event.installing {
                UpdateStatus::Installing {
                    version: event.version,
                }
            } else {
                UpdateStatus::Downloading {
                    version: event.version,
                    downloaded: event.downloaded,
                    total: event.total,
                }
            });
        }
        if let Some(event) = patch.update_ready {
            self.update = Some(UpdateStatus::Ready {
                version: event.version,
            });
        }
        if patch.update_cleared.is_some() {
            self.update = None;
        }
        if let Some(event) = patch.bookmark_menu {
            self.bookmark_menu = event;
        }
        if let Some(event) = patch.bookmark_edit {
            self.bookmark_edit = event;
        }
        if let Some(event) = patch.spaces {
            self.spaces = event;
        }
        if let Some(event) = patch.space_form {
            self.space_form = event;
        }
        if let Some(effect) = patch.reload {
            self.reload_revision = self.reload_revision.max(effect.revision);
        }
        if let Some(effect) = patch.overlay_dismiss {
            self.overlay_dismiss_revision = self.overlay_dismiss_revision.max(effect.revision);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vmux_api::BinEvent;
    use vmux_api::bookmark::BookmarkRenameEffect;
    use vmux_contract::layout::LAYOUT_UI_STATE_ID;

    #[test]
    fn layout_ui_state_id_matches_shared_contract() {
        assert_eq!(LayoutUiState::ID, LAYOUT_UI_STATE_ID);
    }

    #[test]
    fn patches_build_a_retained_tree() {
        let mut state = LayoutUiState::default();

        vmux_api::UiStateProjection::apply(
            &mut state,
            BookmarkMenuEffect {
                rename: BookmarkRenameEffect {
                    revision: 4,
                    uuid: "bookmark".to_string(),
                },
                ..Default::default()
            }
            .into(),
        );
        vmux_api::UiStateProjection::apply(&mut state, ReloadEffect { revision: 7 }.into());

        assert_eq!(state.bookmark_menu.rename.revision, 4);
        assert_eq!(state.bookmark_menu.rename.uuid, "bookmark");
        assert_eq!(state.reload_revision, 7);
    }
}
