use serde::{Deserialize, Serialize};

#[vmux_api::contract(Copy, Default, Eq)]
pub enum AnnotationTool {
    #[default]
    Auto,
    Pin,
    Box,
}

#[vmux_api::contract(Copy, Default, Eq)]
pub enum AnnotationStatus {
    #[default]
    Open,
    Dispatched,
    Resolved,
    Stale,
}

#[vmux_api::contract(Copy, Default, Eq)]
pub enum AnnotationDiffSide {
    Left,
    #[default]
    Right,
}

#[vmux_api::contract(Default, Eq)]
pub struct VisualRegion {
    pub x_bp: u16,
    pub y_bp: u16,
    pub width_bp: u16,
    pub height_bp: u16,
    pub crop_path: Option<String>,
    pub context_path: Option<String>,
}

#[vmux_api::contract(Eq)]
pub enum AnnotationAnchor {
    VisualRegion {
        url: String,
        title: String,
        page_kind: String,
        region: VisualRegion,
    },
    ImageRegion {
        file_path: String,
        image_width: u32,
        image_height: u32,
        region: VisualRegion,
    },
    BrowserElement {
        url: String,
        title: String,
        css_selector: String,
        dom_path: String,
        role: String,
        accessible_name: String,
        text_excerpt: String,
        region: VisualRegion,
    },
    DiffLine {
        repo_root: String,
        file_path: String,
        side: AnnotationDiffSide,
        start_line: u32,
        end_line: u32,
        hunk_header: String,
        code_excerpt: String,
    },
    CodeRange {
        file_path: String,
        start_line: u32,
        end_line: u32,
        symbol: Option<String>,
        code_excerpt: String,
    },
}

impl Default for AnnotationAnchor {
    fn default() -> Self {
        Self::VisualRegion {
            url: String::new(),
            title: String::new(),
            page_kind: String::new(),
            region: VisualRegion::default(),
        }
    }
}

#[vmux_api::contract(Default, Eq)]
pub struct AnnotationDraft {
    pub anchor: AnnotationAnchor,
    pub body: String,
}

#[vmux_api::contract(Default, Eq)]
pub struct AnnotationDragOrigin {
    pub x_bp: u16,
    pub y_bp: u16,
}

#[vmux_api::contract(Default, Eq)]
pub struct AnnotationDragPreview {
    pub x_bp: u16,
    pub y_bp: u16,
    pub width_bp: u16,
    pub height_bp: u16,
}

#[vmux_api::contract(Default, Eq)]
pub struct AnnotationHoverTarget {
    pub url: String,
    pub ref_id: u32,
    pub css_selector: String,
    pub role: String,
    pub accessible_name: String,
    pub text_excerpt: String,
    pub x_bp: u16,
    pub y_bp: u16,
    pub width_bp: u16,
    pub height_bp: u16,
}

#[vmux_api::contract(Default, Eq)]
pub struct AnnotationItem {
    pub id: String,
    pub number: u32,
    pub space_id: String,
    pub anchor: AnnotationAnchor,
    pub body: String,
    pub status: AnnotationStatus,
    pub created_at_secs: u64,
    pub updated_at_secs: u64,
}

#[vmux_api::ui_state(Default, Eq)]
pub struct AnnotationUiState {
    pub mode_active: bool,
    pub tray_open: bool,
    pub tool: AnnotationTool,
    pub space_id: String,
    pub open_count: u32,
    pub items: Vec<AnnotationItem>,
    pub drag_origin: Option<AnnotationDragOrigin>,
    pub drag_preview: Option<AnnotationDragPreview>,
    pub hover_target: Option<AnnotationHoverTarget>,
    pub draft: Option<AnnotationDraft>,
    pub quick_note_draft: String,
    pub last_error: Option<String>,
}

#[vmux_api::ui_event(Copy, Default, Eq)]
pub struct AnnotationModeToggleRequest {
    pub active: Option<bool>,
    pub tool: Option<AnnotationTool>,
}

#[vmux_api::ui_event(Copy, Default, Eq)]
pub struct AnnotationTrayToggleRequest {
    pub open: Option<bool>,
}

#[vmux_api::ui_event(Copy, Default, Eq)]
pub struct AnnotationDragStartRequest {
    pub x_bp: u16,
    pub y_bp: u16,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct AnnotationPointerMoveRequest {
    pub x_bp: u16,
    pub y_bp: u16,
    pub url: String,
    pub page_kind: String,
}

#[vmux_api::ui_event(Copy, Default, Eq)]
pub struct AnnotationHoverClearRequest;

#[vmux_api::ui_event(Copy, Default, Eq)]
pub struct AnnotationReconcileRequest;

#[vmux_api::ui_event(Default, Eq)]
pub struct AnnotationDragEndRequest {
    pub x_bp: u16,
    pub y_bp: u16,
    pub url: String,
    pub title: String,
    pub page_kind: String,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct AnnotationDraftOpenRequest {
    pub anchor: AnnotationAnchor,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct AnnotationDraftBodyRequest {
    pub body: String,
}

#[vmux_api::ui_event(Copy, Default, Eq)]
pub struct AnnotationDraftCommitRequest;

#[vmux_api::ui_event(Copy, Default, Eq)]
pub struct AnnotationDraftCancelRequest;

#[vmux_api::ui_event(Default, Eq)]
pub struct AnnotationQuickNoteBodyRequest {
    pub body: String,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct AnnotationCreateRequest {
    pub anchor: AnnotationAnchor,
    pub body: String,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct AnnotationUpdateRequest {
    pub id: String,
    pub body: String,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct AnnotationStatusRequest {
    pub id: String,
    pub status: AnnotationStatus,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct AnnotationDeleteRequest {
    pub id: String,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct AnnotationJumpRequest {
    pub id: String,
}

#[vmux_api::ui_event(Copy, Default, Eq)]
pub struct AnnotationClearResolvedRequest;

#[vmux_api::ui_event(Default, Eq)]
pub struct AnnotationDispatchSessionRequest {
    pub ids: Vec<String>,
    pub extra_instruction: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredSpaceAnnotations {
    pub version: u32,
    pub next_number: u32,
    pub items: Vec<AnnotationItem>,
}
