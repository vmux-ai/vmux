use bevy_ecs::prelude::{Entity, Has, Query};
use bevy_ecs::system::SystemParam;

use crate::components::{
    DisplayBounds, DisplayId, DisplayName, DisplayRefreshRate, DisplayScaleFactor, DisplayWorkArea,
    PrimaryDisplay,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DisplayInfo<'a> {
    pub entity: Entity,
    pub id: &'a DisplayId,
    pub name: &'a DisplayName,
    pub bounds: DisplayBounds,
    pub work_area: DisplayWorkArea,
    pub scale_factor: DisplayScaleFactor,
    pub refresh_rate: DisplayRefreshRate,
    pub is_primary: bool,
}

type DisplayQueryItem<'a> = (
    Entity,
    &'a DisplayId,
    &'a DisplayName,
    &'a DisplayBounds,
    &'a DisplayWorkArea,
    &'a DisplayScaleFactor,
    &'a DisplayRefreshRate,
    bool,
);

type DisplayReadQuery = (
    Entity,
    &'static DisplayId,
    &'static DisplayName,
    &'static DisplayBounds,
    &'static DisplayWorkArea,
    &'static DisplayScaleFactor,
    &'static DisplayRefreshRate,
    Has<PrimaryDisplay>,
);

#[derive(SystemParam)]
pub struct Displays<'w, 's> {
    query: Query<'w, 's, DisplayReadQuery>,
}

impl Displays<'_, '_> {
    pub fn primary(&self) -> Option<DisplayInfo<'_>> {
        self.query.iter().find(|item| item.7).map(Self::into_info)
    }

    pub fn by_id(&self, id: &DisplayId) -> Option<DisplayInfo<'_>> {
        self.query
            .iter()
            .find(|item| item.1 == id)
            .map(Self::into_info)
    }

    pub fn display_at(&self, x: i32, y: i32) -> Option<DisplayInfo<'_>> {
        let px = i64::from(x);
        let py = i64::from(y);
        self.query
            .iter()
            .find(|item| {
                let bounds = item.3;
                let left = i64::from(bounds.x);
                let top = i64::from(bounds.y);
                let right = left + i64::from(bounds.width);
                let bottom = top + i64::from(bounds.height);
                px >= left && px < right && py >= top && py < bottom
            })
            .map(Self::into_info)
    }

    pub fn all(&self) -> Vec<DisplayInfo<'_>> {
        let mut items: Vec<DisplayInfo<'_>> = self.query.iter().map(Self::into_info).collect();
        items.sort_by(|left, right| {
            right
                .is_primary
                .cmp(&left.is_primary)
                .then_with(|| left.id.cmp(right.id))
        });
        items
    }

    fn into_info(item: DisplayQueryItem<'_>) -> DisplayInfo<'_> {
        DisplayInfo {
            entity: item.0,
            id: item.1,
            name: item.2,
            bounds: *item.3,
            work_area: *item.4,
            scale_factor: *item.5,
            refresh_rate: *item.6,
            is_primary: item.7,
        }
    }
}
