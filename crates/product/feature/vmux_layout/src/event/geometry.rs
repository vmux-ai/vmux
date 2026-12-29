pub use vmux_contract::layout::{
    CEF_RESERVED_HEIGHT_PX, ClampedSideSheetWidth, HEADER_HEIGHT_PX, SIDE_SHEET_GAP_PX,
    SIDE_SHEET_MAX_WIDTH_PX, SIDE_SHEET_MIN_WIDTH_PX, SIDE_SHEET_WIDTH_PX, SideSheetResizeEvent,
    TRAFFIC_LIGHTS_PAD_PX, WINDOW_PAD_PX, WindowDragRegionEvent,
};

#[vmux_api::contract(Default, Eq)]
pub struct ReloadEffect {
    pub revision: u64,
}

#[vmux_api::contract(Copy)]
#[serde(default)]
pub struct LayoutGeometry {
    pub zen: bool,
    pub url_bar_hidden: bool,
    pub header_open: bool,
    pub side_sheet_open: bool,
    pub header_peek: bool,
    pub side_sheet_peek: bool,
    pub header_height: f32,
    pub side_sheet_width: f32,
    pub side_sheet_content_width: f32,
    pub pane_gap: f32,
    pub radius: f32,
    pub header_left: Option<f32>,
    pub header_top: Option<f32>,
    pub header_right: Option<f32>,
    pub window_pad_top: f32,
    pub window_pad_right: f32,
    pub window_pad_bottom: f32,
    pub window_pad_left: f32,
}

impl Default for LayoutGeometry {
    fn default() -> Self {
        Self {
            zen: false,
            url_bar_hidden: false,
            header_open: false,
            side_sheet_open: false,
            header_peek: false,
            side_sheet_peek: false,
            header_height: HEADER_HEIGHT_PX,
            side_sheet_width: 280.0,
            side_sheet_content_width: 280.0,
            pane_gap: SIDE_SHEET_GAP_PX,
            radius: 0.0,
            header_left: None,
            header_top: None,
            header_right: None,
            window_pad_top: 0.0,
            window_pad_right: WINDOW_PAD_PX,
            window_pad_bottom: WINDOW_PAD_PX,
            window_pad_left: 0.0,
        }
    }
}

impl LayoutGeometry {
    pub const SPACES_ROW_HEIGHT_PX: f32 = 28.0;
}
