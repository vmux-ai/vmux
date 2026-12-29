use std::path::Path;

use vmux_api::PageIcon;
use vmux_ecs::PageMetadata;

pub use crate::PANE_GAP_PX;
pub use feedback::{
    DismissToastUiRequest, FeedbackConfirmPrompt, FeedbackToastRow, FeedbackToastSeverity,
    FeedbackUiState, ResolveConfirmPromptUiRequest, TriggerToastActionUiRequest,
};
pub use geometry::{
    CEF_RESERVED_HEIGHT_PX, ClampedSideSheetWidth, HEADER_HEIGHT_PX, LayoutGeometry, ReloadEffect,
    SIDE_SHEET_GAP_PX, SIDE_SHEET_MAX_WIDTH_PX, SIDE_SHEET_MIN_WIDTH_PX, SIDE_SHEET_WIDTH_PX,
    SideSheetResizeEvent, TRAFFIC_LIGHTS_PAD_PX, WINDOW_PAD_PX, WindowDragRegionEvent,
};
pub use session::{
    ActiveSession, ActiveSessionState, ActiveTask, ActiveWorkspaceProject, HeaderState,
    TabBoundary, TabBoundaryState, WorkspaceBranch,
};
pub use side_sheet::{
    BookmarkEntryState, BookmarkFolderState, BookmarkPinState, BookmarkTreeState, BookmarkUiState,
    LayoutNode, LayoutOverlayDismissEffect, LayoutOverlayEvent, LayoutOverlayKind, PaneNode,
    PaneTreeState, SideSheetPane, SideSheetProjectOpenRequest, SideSheetProjectPageOpenRequest,
    SideSheetSectionRequest, SideSheetStackActivateRequest, SideSheetStackCloseRequest,
    SideSheetStackCreateRequest, SideSheetState, SplitDirection, StackNode, StackRevealTarget,
};
pub use vmux_api::remote::UiRemote as RemoteUiState;
pub use vmux_api::remote::{
    RemoteCopyEvent, RemoteDevice, RemotePairingDismissRequest, RemotePairingShowRequest,
    RemotePhase, RemoteRequest, RemoteRevokeRequest,
};

mod feedback;
mod geometry;
mod session;
mod side_sheet;

#[vmux_api::ui_event]
pub struct HeaderBackRequest;

#[vmux_api::ui_event]
pub struct HeaderForwardRequest;

#[vmux_api::ui_event]
pub struct HeaderReloadRequest;

#[vmux_api::ui_event]
pub struct HeaderStopRequest;

#[vmux_api::ui_event]
pub struct HeaderAddressFocusRequest;

#[vmux_api::ui_event]
pub struct HeaderPrivacyMaskToggleRequest;

#[vmux_api::contract(Default, Eq)]
pub struct StackNavigationState {
    pub stacks: Vec<StackRow>,
    #[serde(default)]
    pub can_go_back: bool,
    #[serde(default)]
    pub can_go_forward: bool,
    #[serde(default)]
    pub is_zoomed: bool,
}

#[vmux_api::contract(Eq)]
pub struct StackRow {
    pub title: String,
    pub url: String,
    #[serde(default)]
    pub icon: PageIcon,
    pub is_active: bool,
    #[serde(default)]
    pub bg_color: Option<String>,
    #[serde(default)]
    pub address: AddressParts,
}

#[vmux_api::contract(Default, Eq)]
pub struct AddressParts {
    pub origin: String,
    pub rest: String,
}

impl AddressParts {
    pub fn web(url: &str, title: &str) -> Self {
        let host = url
            .trim()
            .strip_prefix("https://")
            .or_else(|| url.trim().strip_prefix("http://"))
            .and_then(|rest| rest.split(['/', '?', '#']).next())
            .filter(|host| !host.is_empty())
            .unwrap_or_default();
        let title = title.trim();
        if title.is_empty() {
            return match host.is_empty() {
                true => Self {
                    origin: String::new(),
                    rest: url.into(),
                },
                false => Self {
                    origin: host.into(),
                    rest: String::new(),
                },
            };
        }
        Self {
            origin: host.into(),
            rest: title.into(),
        }
    }

    pub fn internal(url: &str) -> Self {
        let url = url.trim_end_matches('/');
        let decoded = percent_encoding::percent_decode_str(url).decode_utf8_lossy();
        Self {
            origin: String::new(),
            rest: decoded.into(),
        }
    }

    pub fn in_repo(path: &Path, root: &Path, name: &str, branch: &str) -> Self {
        let Ok(rest) = path.strip_prefix(root) else {
            return Self {
                origin: String::new(),
                rest: path.to_string_lossy().into(),
            };
        };
        let origin = match branch.is_empty() {
            true => name.to_string(),
            false => format!("{name}@{branch}"),
        };
        Self {
            origin,
            rest: rest.to_string_lossy().into(),
        }
    }

    pub fn on_disk(path: &Path, home: &Path) -> Self {
        match path.strip_prefix(home) {
            Ok(rest) => Self {
                origin: "~".into(),
                rest: rest.to_string_lossy().into(),
            },
            Err(_) => Self {
                origin: "/".into(),
                rest: path.to_string_lossy().trim_start_matches('/').into(),
            },
        }
    }
}

#[vmux_api::contract(Default, Eq)]
pub struct TabListState {
    pub tabs: Vec<TabRow>,
}

#[vmux_api::contract(Default, Eq)]
pub struct TabStripState {
    pub tabs: Vec<TabStripRow>,
    pub order: Vec<String>,
    pub drag_region_revision: String,
}

#[vmux_api::contract(Eq)]
pub struct TabStripRow {
    pub tab: TabRow,
    pub display_title: String,
    pub metadata: PageMetadata,
}

#[vmux_api::contract(Eq)]
pub struct TabRow {
    pub id: String,
    pub name: String,
    pub is_active: bool,
    #[serde(default)]
    pub bg_color: Option<String>,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub icon: PageIcon,
    #[serde(default)]
    pub is_done_unseen: bool,
    #[serde(default)]
    pub has_activity_unseen: bool,
    #[serde(default)]
    pub has_silence_unseen: bool,
    #[serde(default)]
    pub has_bell_unseen: bool,
}

#[vmux_api::ui_event]
pub struct TabCreateRequest;

#[vmux_api::ui_event(Eq)]
pub struct TabCloseRequest {
    pub tab_id: Option<String>,
}

#[vmux_api::ui_event(Eq)]
pub struct TabActivateRequest {
    pub tab_id: String,
}

#[vmux_api::ui_event(Eq)]
pub struct TabReorderRequest {
    pub tab_id: String,
    pub target_tab_id: String,
    pub drop_placement: TabDropPlacement,
}

#[vmux_api::contract(Copy, Eq)]
pub enum TabDropPlacement {
    Before,
    After,
}

impl TabDropPlacement {
    pub fn destination(self, from: usize, target: usize, len: usize) -> usize {
        let destination = match self {
            Self::Before if from < target => target.saturating_sub(1),
            Self::Before => target,
            Self::After if from < target => target,
            Self::After => target.saturating_add(1),
        };
        destination.min(len.saturating_sub(1))
    }
}

#[vmux_api::contract(Default)]
pub struct UpdateReady {
    pub version: String,
}

#[vmux_api::contract(Default)]
pub struct UpdateProgress {
    pub version: String,
    pub downloaded: u64,
    pub total: u64,
    pub installing: bool,
}

#[vmux_api::contract]
pub struct UpdateCleared;

#[cfg(test)]
mod tests;
