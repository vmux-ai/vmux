use bevy_cef::prelude::Browsers;
use bevy_ecs::prelude::{Entity, NonSend, Query, Res, With};
use bevy_ecs::system::SystemParam;

use super::edit::document::Revision;
use super::editing::ClipboardHandle;
use super::editor::FileView;

#[derive(SystemParam)]
pub(super) struct Surface<'w, 's> {
    browsers: Option<NonSend<'w, Browsers>>,
    files: Query<'w, 's, Entity, With<FileView>>,
}

impl Surface<'_, '_> {
    pub(super) fn available(&self) -> bool {
        self.browsers.is_some()
    }

    pub(super) fn can_emit_to(&self, entity: &Entity) -> bool {
        if !self.files.contains(*entity) {
            return false;
        }
        let Some(browsers) = self.browsers.as_deref() else {
            return false;
        };
        browsers.can_emit_to(entity)
    }

    pub(super) fn has_browser(&self, entity: Entity) -> bool {
        self.browsers
            .as_deref()
            .is_some_and(|browsers| browsers.has_browser(entity))
    }

    pub(super) fn attach_media_overlay(&self, entity: &Entity, path: &str) {
        if let Some(browsers) = self.browsers.as_deref() {
            browsers.attach_media_overlay(entity, path);
        }
    }

    pub(super) fn set_media_overlay(
        &self,
        entity: &Entity,
        path: &str,
        rect: (f32, f32, f32, f32),
    ) {
        if let Some(browsers) = self.browsers.as_deref() {
            browsers.set_media_overlay(entity, path, rect);
        }
    }

    pub(super) fn detach_media_overlay(&self, entity: &Entity) {
        if let Some(browsers) = self.browsers.as_deref() {
            browsers.detach_media_overlay(entity);
        }
    }
}

#[derive(SystemParam)]
pub(super) struct Clipboard<'w, 's> {
    handle: Option<Res<'w, ClipboardHandle>>,
    documents: Query<'w, 's, Entity, With<Revision>>,
}

impl Clipboard<'_, '_> {
    pub(super) fn read(&mut self, entity: Entity) -> Option<String> {
        if !self.documents.contains(entity) {
            return None;
        }
        if !self.handle.as_deref()?.0 {
            return None;
        }
        vmux_ecs::clipboard::Clipboard::read_text()
    }

    pub(super) fn write(&mut self, entity: Entity, text: String) -> bool {
        if !self.documents.contains(entity) {
            return false;
        }
        self.handle
            .as_deref()
            .is_some_and(|handle| handle.0 && vmux_ecs::clipboard::Clipboard::write_blocking(&text))
    }
}
