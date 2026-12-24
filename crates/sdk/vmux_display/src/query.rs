use bevy_ecs::prelude::{Entity, Has, Query};
use bevy_ecs::query::QueryData;

use crate::components::{
    DisplayBounds, DisplayId, DisplayName, DisplayRefreshRate, DisplayScaleFactor, DisplayWorkArea,
    PrimaryDisplay,
};

#[derive(QueryData)]
pub struct DisplayQuery {
    pub entity: Entity,
    pub id: &'static DisplayId,
    pub name: &'static DisplayName,
    pub bounds: &'static DisplayBounds,
    pub work_area: &'static DisplayWorkArea,
    pub scale_factor: &'static DisplayScaleFactor,
    pub refresh_rate: &'static DisplayRefreshRate,
    pub is_primary: Has<PrimaryDisplay>,
}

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

impl<'a> From<DisplayQueryItem<'a, '_>> for DisplayInfo<'a> {
    fn from(item: DisplayQueryItem<'a, '_>) -> Self {
        Self {
            entity: item.entity,
            id: item.id,
            name: item.name,
            bounds: *item.bounds,
            work_area: *item.work_area,
            scale_factor: *item.scale_factor,
            refresh_rate: *item.refresh_rate,
            is_primary: item.is_primary,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DisplayPointHit(pub bool);

impl From<(DisplayBounds, i32, i32)> for DisplayPointHit {
    fn from((bounds, x, y): (DisplayBounds, i32, i32)) -> Self {
        let px = i64::from(x);
        let py = i64::from(y);
        let left = i64::from(bounds.x);
        let top = i64::from(bounds.y);
        let right = left + i64::from(bounds.width);
        let bottom = top + i64::from(bounds.height);
        Self(px >= left && px < right && py >= top && py < bottom)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SortedDisplays<'a>(pub Vec<DisplayInfo<'a>>);

impl<'a, 'w, 's> From<&'a Query<'w, 's, DisplayQuery>> for SortedDisplays<'a> {
    fn from(query: &'a Query<'w, 's, DisplayQuery>) -> Self {
        let mut items: Vec<DisplayInfo<'a>> = query.iter().map(DisplayInfo::from).collect();
        items.sort_by(|left, right| {
            right
                .is_primary
                .cmp(&left.is_primary)
                .then_with(|| left.id.cmp(right.id))
        });
        Self(items)
    }
}
