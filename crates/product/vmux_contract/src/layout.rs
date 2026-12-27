#[cfg(feature = "contracts")]
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use bevy_ecs::entity::EntityHashSet;
use bevy_ecs::prelude::{Component, Entity, EntityEvent, Message, ReflectComponent};
use bevy_reflect::Reflect;
use serde::{Deserialize, Serialize};
#[cfg(feature = "product")]
use vmux_api::browser::BrowserModalState;
use vmux_ecs::pane::{PANE_GAP_PX, PaneSplitDirection};
use vmux_ecs::time::Clock;
#[cfg(feature = "settings")]
use vmux_feature::settings::SettingsSection;
#[cfg(feature = "flex")]
use vmux_flex::prelude::ComputedNode;

pub const HEADER_HEIGHT_PX: f32 = 76.0;
pub const TRAFFIC_LIGHTS_PAD_PX: f32 = 80.0;
pub const CEF_RESERVED_HEIGHT_PX: f32 = HEADER_HEIGHT_PX;
pub const WINDOW_PAD_PX: f32 = 8.0;
pub const SIDE_SHEET_GAP_PX: f32 = 8.0;
pub const SIDE_SHEET_WIDTH_PX: f32 = 220.0;
pub const SIDE_SHEET_MIN_WIDTH_PX: f32 = 160.0;
pub const SIDE_SHEET_MAX_WIDTH_PX: f32 = 640.0;
pub const WINDOW_BACKGROUND_DARK_SRGB: [f32; 3] = [0.16, 0.16, 0.16];
pub const WINDOW_BACKGROUND_LIGHT_SRGB: [f32; 3] = [0.9, 0.9, 0.9];
pub const ERROR_PAGE_URL: &str = "vmux://error/";
pub const LAYOUT_UI_STATE_ID: &str = "layout_ui_state@11";

#[derive(Component)]
pub struct Header;

#[derive(Component, Reflect, Default)]
#[component(storage = "SparseSet")]
#[reflect(Component)]
#[type_path = "vmux_desktop::layout"]
pub struct Open;

#[derive(Component)]
pub struct SideSheet;

#[derive(Component, Default, Debug)]
#[component(storage = "SparseSet")]
pub struct LayoutHidden;

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ZenPeek {
    pub header: bool,
    pub side_sheet: bool,
}

#[derive(Component, Default)]
#[component(storage = "SparseSet")]
pub struct PendingWebviewReveal(pub u8);

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct SplitEntrance {
    pub direction: PaneSplitDirection,
    pub before: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimeoutDisposition {
    Rollback,
    Commit,
}

#[derive(Component, Clone, Debug)]
pub struct PresentationTransition {
    pub outgoing: Entity,
    pub retire: Vec<Entity>,
    pub reset_tab: Option<Entity>,
    pub timeout: TimeoutDisposition,
    pub deadline: Instant,
}

impl PartialEq for PresentationTransition {
    fn eq(&self, other: &Self) -> bool {
        self.outgoing == other.outgoing
            && self.retire == other.retire
            && self.reset_tab == other.reset_tab
            && self.timeout == other.timeout
    }
}

impl Eq for PresentationTransition {}

impl From<Entity> for PresentationTransition {
    fn from(outgoing: Entity) -> Self {
        Self {
            outgoing,
            retire: Vec::new(),
            reset_tab: None,
            timeout: TimeoutDisposition::Rollback,
            deadline: Clock::real().now() + Duration::from_secs(10),
        }
    }
}

impl From<(Entity, Entity, Option<&PresentationTransition>)> for PresentationTransition {
    fn from(
        (outgoing, retire, pending): (Entity, Entity, Option<&PresentationTransition>),
    ) -> Self {
        let mut transition = Self::from(outgoing);
        transition.retire = vec![retire];
        transition.timeout = TimeoutDisposition::Commit;
        if let Some(pending) = pending {
            let mut retained = transition.retire.iter().copied().collect::<EntityHashSet>();
            for entity in &pending.retire {
                if retained.insert(*entity) {
                    transition.retire.push(*entity);
                }
            }
            if transition.reset_tab.is_none() {
                transition.reset_tab = pending.reset_tab;
            }
            if pending.timeout == TimeoutDisposition::Commit {
                transition.timeout = TimeoutDisposition::Commit;
            }
        }
        transition
    }
}

impl From<(PresentationTransition, Entity)> for PresentationTransition {
    fn from((mut transition, entity): (PresentationTransition, Entity)) -> Self {
        if !transition.retire.contains(&entity) {
            transition.retire.push(entity);
        }
        transition.timeout = TimeoutDisposition::Commit;
        transition
    }
}

#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct WindowBackground(pub [f32; 4]);

impl Default for WindowBackground {
    fn default() -> Self {
        Self([0.0, 0.0, 0.0, 1.0])
    }
}

#[cfg(feature = "flex")]
#[derive(Component, Clone, Copy)]
pub struct StackRect(pub ComputedNode);

#[derive(Message, Clone, Copy)]
pub struct NativeSelectionCommitted;

#[derive(Message, Clone, Copy)]
pub struct NativeSurfaceReused {
    pub surface: Entity,
}

#[derive(Message, Clone, Copy)]
pub struct LayoutOverlayOpened {
    pub layout: Entity,
}

#[derive(EntityEvent, Clone, Copy, Debug)]
pub struct LayoutOverlayDismissRequest {
    #[event_target]
    pub layout: Entity,
}

#[cfg(feature = "contracts")]
#[vmux_api::contract(Copy, Eq, Default)]
pub enum LayoutOverlayKind {
    #[default]
    Panel,
    Popover,
}

#[cfg(feature = "contracts")]
#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct LayoutOverlayActive(pub BTreeMap<String, LayoutOverlayKind>);

#[cfg(feature = "contracts")]
impl From<(String, LayoutOverlayKind)> for LayoutOverlayActive {
    fn from((id, kind): (String, LayoutOverlayKind)) -> Self {
        Self(BTreeMap::from([(id, kind)]))
    }
}

#[cfg(feature = "contracts")]
impl From<(&str, LayoutOverlayKind)> for LayoutOverlayActive {
    fn from((id, kind): (&str, LayoutOverlayKind)) -> Self {
        Self(BTreeMap::from([(id.to_string(), kind)]))
    }
}

#[cfg(feature = "contracts")]
#[vmux_api::ui_event(Copy)]
pub struct SideSheetResizeEvent {
    pub width: f32,
    pub settled: bool,
}

#[cfg(feature = "contracts")]
impl SideSheetResizeEvent {
    pub fn live(width: f32) -> Self {
        Self {
            width,
            settled: false,
        }
    }

    pub fn settled(width: f32) -> Self {
        Self {
            width,
            settled: true,
        }
    }

    pub fn clamped(self) -> f32 {
        if !self.width.is_finite() {
            return SIDE_SHEET_WIDTH_PX;
        }
        self.width
            .clamp(SIDE_SHEET_MIN_WIDTH_PX, SIDE_SHEET_MAX_WIDTH_PX)
    }
}

#[cfg(feature = "contracts")]
#[vmux_api::ui_event(Default)]
pub struct WindowDragRegionEvent {
    pub id: String,
    #[serde(default)]
    pub removed: bool,
    #[serde(default)]
    pub blocked: bool,
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
}

#[cfg(feature = "contracts")]
impl WindowDragRegionEvent {
    pub fn is_finite(&self) -> bool {
        self.left.is_finite()
            && self.top.is_finite()
            && self.width.is_finite()
            && self.height.is_finite()
    }
}

#[cfg(feature = "product")]
#[derive(Component, Clone, Debug, Default, PartialEq)]
pub struct BrowserModalProjection(pub BrowserModalState);

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, Component)]
#[serde(default)]
pub struct LayoutSettings {
    pub radius: f32,
    pub window: WindowSettings,
    pub pane: PaneSettings,
    pub side_sheet: SideSheetSettings,
    pub focus_ring: FocusRingSettings,
}

impl Default for LayoutSettings {
    fn default() -> Self {
        Self {
            radius: 8.0,
            window: WindowSettings::default(),
            pane: PaneSettings::default(),
            side_sheet: SideSheetSettings::default(),
            focus_ring: FocusRingSettings::default(),
        }
    }
}

#[cfg(feature = "settings")]
impl SettingsSection for LayoutSettings {
    const KEY: Option<&'static str> = Some("layout");
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct SideSheetSettings {
    #[serde(default = "SideSheetSettings::default_width")]
    pub width: f32,
}

impl SideSheetSettings {
    fn default_width() -> f32 {
        SIDE_SHEET_WIDTH_PX
    }
}

impl Default for SideSheetSettings {
    fn default() -> Self {
        Self {
            width: Self::default_width(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct WindowSettings {
    #[serde(default = "WindowSettings::default_padding")]
    pub padding: f32,
}

impl WindowSettings {
    fn default_padding() -> f32 {
        WINDOW_PAD_PX
    }

    pub fn pad_top(&self) -> f32 {
        self.padding
    }

    pub fn pad_right(&self) -> f32 {
        self.padding
    }

    pub fn pad_bottom(&self) -> f32 {
        self.padding
    }

    pub fn pad_left(&self) -> f32 {
        self.padding
    }
}

impl Default for WindowSettings {
    fn default() -> Self {
        Self {
            padding: Self::default_padding(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct FocusRingColor {
    pub r: f32,
    pub g: f32,
    pub b: f32,
}

impl Default for FocusRingColor {
    fn default() -> Self {
        Self {
            r: 0.45,
            g: 0.52,
            b: 0.72,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct FocusRingSettings {
    #[serde(default = "FocusRingSettings::default_width")]
    pub width: f32,
    #[serde(default = "FocusRingSettings::default_color")]
    pub color: FocusRingColor,
}

impl FocusRingSettings {
    fn default_width() -> f32 {
        1.5
    }

    fn default_color() -> FocusRingColor {
        FocusRingColor::default()
    }
}

impl Default for FocusRingSettings {
    fn default() -> Self {
        Self {
            width: Self::default_width(),
            color: Self::default_color(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct PaneSettings {
    #[serde(default = "PaneSettings::default_gap")]
    pub gap: f32,
    #[serde(default = "PaneSettings::default_focus_follows_mouse")]
    pub focus_follows_mouse: bool,
}

impl PaneSettings {
    fn default_gap() -> f32 {
        PANE_GAP_PX
    }

    fn default_focus_follows_mouse() -> bool {
        true
    }
}

impl Default for PaneSettings {
    fn default() -> Self {
        Self {
            gap: Self::default_gap(),
            focus_follows_mouse: Self::default_focus_follows_mouse(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::LayoutSettings;

    #[test]
    fn layout_settings_default_matches_deserialized_radius() {
        let default = LayoutSettings::default();
        let deserialized: LayoutSettings = serde_json::from_str("{}").expect("empty object parses");
        assert_eq!(default.radius, 8.0);
        assert_eq!(default, deserialized);
    }
}
