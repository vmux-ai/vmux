use crate::protocol::{ExtensionApiError, ExtensionCallerContext};

use super::super::model::ExtensionModel;
use super::{
    ExtensionWindowSequence, VirtualWindows, WINDOW_ID_CURRENT, WINDOW_ID_NONE, WindowUrlMatch,
};

impl VirtualWindows<'_, '_> {
    pub(super) fn focused_host_id(model: &ExtensionModel) -> Option<i32> {
        model
            .windows
            .iter()
            .find(|window| window.focused)
            .map(|window| window.id)
    }

    pub(super) fn focus_fallback(host_window_id: Option<i32>, model: &ExtensionModel) -> i32 {
        if let Some(id) = host_window_id
            && model.windows.iter().any(|window| window.id == id)
        {
            return id;
        }
        Self::focused_host_id(model)
            .or_else(|| model.windows.first().map(|window| window.id))
            .unwrap_or(WINDOW_ID_NONE)
    }

    pub(super) fn contains_id_for(
        &self,
        id: i32,
        extension_id: &str,
        model: &ExtensionModel,
    ) -> bool {
        self.windows
            .iter()
            .any(|(entity, wid, ..)| wid.0 == id && self.is_owned_by(entity, extension_id))
            || model.windows.iter().any(|window| window.id == id)
    }

    pub(super) fn current_id(
        &self,
        caller: &ExtensionCallerContext,
        model: &ExtensionModel,
    ) -> Option<i32> {
        let ext = caller.extension_id();
        if let Some(caller_url) = caller.url()
            && let Some(id) = self
                .windows
                .iter()
                .filter(|(entity, _, _, _, urls, _, _)| {
                    self.is_owned_by(*entity, ext)
                        && urls
                            .0
                            .iter()
                            .any(|url| WindowUrlMatch(url).page_matches(caller_url))
                })
                .map(|(_, wid, ..)| wid.0)
                .min()
        {
            return Some(id);
        }
        if let Some(id) = self
            .windows
            .iter()
            .filter(|(entity, _, snapshot, ..)| snapshot.focused && self.is_owned_by(*entity, ext))
            .map(|(_, wid, ..)| wid.0)
            .min()
        {
            return Some(id);
        }
        Self::focused_host_id(model)
            .or_else(|| model.windows.first().map(|window| window.id))
            .or(Some(ExtensionWindowSequence::FALLBACK_HOST_ID))
    }

    pub(super) fn resolve_id(
        &self,
        id: i32,
        caller: &ExtensionCallerContext,
        model: &ExtensionModel,
    ) -> Result<i32, ExtensionApiError> {
        if matches!(id, WINDOW_ID_NONE | WINDOW_ID_CURRENT) {
            return self.current_id(caller, model).ok_or_else(|| {
                ExtensionApiError::new("window_not_found", "current window is unavailable")
            });
        }
        if id < 0 {
            return Err(ExtensionApiError::new(
                "invalid_arguments",
                "windowId is invalid",
            ));
        }
        Ok(id)
    }

    pub(super) fn resolve_native_alias(
        &self,
        id: i32,
        model: &ExtensionModel,
    ) -> Result<i32, ExtensionApiError> {
        if self.windows.iter().any(|(_, wid, ..)| wid.0 == id)
            || model.windows.iter().any(|window| window.id == id)
        {
            return Ok(id);
        }
        if id >= ExtensionWindowSequence::FIRST_ID && id < self.sequence.0 {
            return Err(ExtensionApiError::new(
                "window_not_found",
                "extension window is unavailable",
            ));
        }
        Ok(Self::focused_host_id(model)
            .or_else(|| model.windows.first().map(|window| window.id))
            .unwrap_or(id))
    }
}
