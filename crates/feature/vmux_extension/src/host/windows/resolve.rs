use crate::protocol::{ExtensionApiError, ExtensionCallerContext};

use super::super::model::ExtensionModel;
use super::{
    ExtensionWindowSequence, VirtualWindowUrls, VirtualWindows, WINDOW_ID_CURRENT, WINDOW_ID_NONE,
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

    pub(super) fn contains_id(&self, id: i32, model: &ExtensionModel) -> bool {
        self.windows.iter().any(|(_, wid, ..)| wid.0 == id)
            || model.windows.iter().any(|window| window.id == id)
    }

    pub(super) fn current_id(
        &self,
        caller: &ExtensionCallerContext,
        model: &ExtensionModel,
    ) -> Option<i32> {
        if let Some(caller_url) = caller.url() {
            let mut matched = Vec::new();
            for (_, wid, _, _, urls, _, _) in &self.windows {
                if urls
                    .0
                    .iter()
                    .any(|url| VirtualWindowUrls::page_matches(url, caller_url))
                {
                    matched.push(wid.0);
                }
            }
            matched.sort_unstable();
            if let Some(id) = matched.first().copied() {
                return Some(id);
            }
        }
        let mut focused = Vec::new();
        for (_, wid, snapshot, ..) in &self.windows {
            if snapshot.focused {
                focused.push(wid.0);
            }
        }
        focused.sort_unstable();
        if let Some(id) = focused.first().copied() {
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
        if self.contains_id(id, model) {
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
