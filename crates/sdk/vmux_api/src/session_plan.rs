#[cfg(feature = "bevy")]
use bevy_ecs::reflect::ReflectComponent;

#[vmux_api::contract(Copy, Default, Eq)]
#[cfg_attr(
    feature = "bevy",
    derive(bevy_ecs::prelude::Component, bevy_reflect::Reflect)
)]
#[cfg_attr(feature = "bevy", reflect(Component))]
#[cfg_attr(feature = "bevy", type_path = "vmux_api")]
#[serde(rename_all = "snake_case")]
pub enum PlanItemStatus {
    #[default]
    Pending,
    InProgress,
    Completed,
    Cancelled,
}

#[vmux_api::contract(Copy, Eq)]
#[cfg_attr(
    feature = "bevy",
    derive(bevy_ecs::prelude::Component, bevy_reflect::Reflect)
)]
#[cfg_attr(feature = "bevy", reflect(Component))]
#[cfg_attr(feature = "bevy", type_path = "vmux_api")]
#[serde(rename_all = "snake_case")]
pub enum PlanItemPriority {
    High,
    Medium,
    Low,
}

#[vmux_api::contract(Default, Eq)]
pub struct PlanEntryUpdate {
    pub content: String,
    #[serde(default)]
    pub status: PlanItemStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<PlanItemPriority>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_item_id: Option<String>,
}

#[vmux_api::contract(Default, Eq)]
pub struct PlanItemSnapshot {
    pub id: String,
    pub content: String,
    pub order: u32,
    #[serde(default)]
    pub status: PlanItemStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<PlanItemPriority>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_item_id: Option<String>,
}

#[vmux_api::contract(Default, Eq)]
pub struct PlanSnapshot {
    pub id: String,
    pub revision: u64,
    pub updated_at: i64,
    #[serde(default)]
    pub provider: String,
    #[serde(default)]
    pub items: Vec<PlanItemSnapshot>,
}

#[vmux_api::contract(Default, Eq)]
#[cfg_attr(
    feature = "bevy",
    derive(bevy_ecs::prelude::Component, bevy_reflect::Reflect)
)]
#[cfg_attr(feature = "bevy", reflect(Component))]
#[cfg_attr(feature = "bevy", type_path = "vmux_api")]
pub struct PlanSummary {
    pub revision: u64,
    pub completed: u32,
    pub total: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_item: Option<String>,
}
