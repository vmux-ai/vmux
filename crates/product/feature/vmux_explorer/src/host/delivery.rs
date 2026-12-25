use bevy_cef::prelude::Browsers;
use bevy_ecs::prelude::{Entity, NonSend, Query, With};
use bevy_ecs::system::SystemParam;
use vmux_ecs::event::ExplorerDocument;

#[derive(SystemParam)]
pub(super) struct Surface<'w, 's> {
    browsers: Option<NonSend<'w, Browsers>>,
    documents: Query<'w, 's, Entity, With<ExplorerDocument>>,
}

impl Surface<'_, '_> {
    pub(super) fn available(&self) -> bool {
        self.browsers.is_some()
    }

    pub(super) fn can_emit_to(&self, entity: &Entity) -> bool {
        if !self.documents.contains(*entity) {
            return false;
        }
        let Some(browsers) = self.browsers.as_deref() else {
            return false;
        };
        browsers.can_emit_to(entity)
    }
}
