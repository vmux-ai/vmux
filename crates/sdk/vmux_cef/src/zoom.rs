use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::{Changed, Entity, IntoScheduleConfigs, NonSend, Query};

use crate::common::ZoomLevel;
use crate::core::prelude::{Browsers, set_zoom_level};

pub(crate) struct ZoomPlugin;

impl Plugin for ZoomPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, sync_zoom.run_if(any_changed_zoom));
    }
}

fn any_changed_zoom(zoom: Query<&ZoomLevel, Changed<ZoomLevel>>) -> bool {
    !zoom.is_empty()
}

fn sync_zoom(browsers: NonSend<Browsers>, zoom: Query<(Entity, &ZoomLevel), Changed<ZoomLevel>>) {
    for (entity, zoom_level) in zoom.iter() {
        set_zoom_level(&browsers, &entity, zoom_level.0);
    }
}
