pub use vmux_contract::layout::{
    CEF_RESERVED_HEIGHT_PX, ClampedSideSheetWidth, HEADER_HEIGHT_PX, SIDE_SHEET_GAP_PX,
    SIDE_SHEET_MAX_WIDTH_PX, SIDE_SHEET_MIN_WIDTH_PX, SIDE_SHEET_WIDTH_PX, SideSheetResizeEvent,
    TRAFFIC_LIGHTS_PAD_PX, WINDOW_PAD_PX, WindowDragRegionEvent,
};

#[vmux_api::contract(Default, Eq)]
pub struct ReloadEffect {
    pub revision: u64,
}

#[vmux_api::contract(Copy, Default)]
pub struct LayoutGeometry {
    #[serde(default)]
    pub zen: bool,
    #[serde(default)]
    pub url_bar_hidden: bool,
    #[serde(default)]
    pub header_open: bool,
    #[serde(default)]
    pub side_sheet_open: bool,
    #[serde(default)]
    pub header_peek: bool,
    #[serde(default)]
    pub side_sheet_peek: bool,
    #[serde(default = "LayoutGeometry::default_header_height")]
    pub header_height: f32,
    #[serde(default = "LayoutGeometry::default_side_sheet_width")]
    pub side_sheet_width: f32,
    #[serde(default = "LayoutGeometry::default_side_sheet_width")]
    pub side_sheet_content_width: f32,
    #[serde(default = "LayoutGeometry::default_pane_gap")]
    pub pane_gap: f32,
    #[serde(default)]
    pub radius: f32,
    #[serde(default)]
    pub header_left: Option<f32>,
    #[serde(default)]
    pub header_top: Option<f32>,
    #[serde(default)]
    pub header_right: Option<f32>,
    #[serde(default)]
    pub window_pad_top: f32,
    #[serde(default = "LayoutGeometry::default_window_pad")]
    pub window_pad_right: f32,
    #[serde(default = "LayoutGeometry::default_window_pad")]
    pub window_pad_bottom: f32,
    #[serde(default)]
    pub window_pad_left: f32,
}

impl LayoutGeometry {
    pub const SPACES_ROW_HEIGHT_PX: f32 = 28.0;

    fn default_header_height() -> f32 {
        HEADER_HEIGHT_PX
    }

    fn default_side_sheet_width() -> f32 {
        280.0
    }

    fn default_pane_gap() -> f32 {
        SIDE_SHEET_GAP_PX
    }

    fn default_window_pad() -> f32 {
        WINDOW_PAD_PX
    }

    pub fn main_cef_left(&self) -> f32 {
        if self.side_sheet_open {
            self.window_pad_left + self.side_sheet_width + self.pane_gap
        } else {
            self.window_pad_left
        }
    }

    pub fn main_cef_center_offset(&self) -> f32 {
        (self.main_cef_left() - self.window_pad_right) / 2.0
    }

    pub fn header_left(&self) -> f32 {
        self.header_left.unwrap_or_else(|| self.main_cef_left())
    }

    pub fn header_top(&self) -> f32 {
        self.header_top.unwrap_or(self.window_pad_top)
    }

    pub fn header_right(&self) -> f32 {
        self.header_right.unwrap_or(self.window_pad_right)
    }

    pub fn header_visible(&self) -> bool {
        self.header_open || self.header_peek
    }

    pub fn side_sheet_visible(&self) -> bool {
        self.side_sheet_open || self.side_sheet_peek
    }

    pub fn tab_row_pad_left(&self) -> f32 {
        (TRAFFIC_LIGHTS_PAD_PX - self.header_left()).max(8.0)
    }
}
