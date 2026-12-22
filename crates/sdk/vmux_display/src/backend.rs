use bevy_ecs::prelude::Resource;
use serde::{Deserialize, Serialize};

use crate::components::{
    DisplayBounds, DisplayId, DisplayName, DisplayRefreshRate, DisplayScaleFactor, DisplayWorkArea,
};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DisplaySnapshot {
    pub id: DisplayId,
    pub name: DisplayName,
    pub bounds: DisplayBounds,
    pub work_area: DisplayWorkArea,
    pub scale_factor: DisplayScaleFactor,
    pub refresh_rate: DisplayRefreshRate,
    pub is_primary: bool,
}

#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub enum DisplayBackend {
    #[default]
    Native,
    Scripted(Vec<DisplaySnapshot>),
}
