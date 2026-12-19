use crate::protocol::ExtensionApiError;

use super::super::model::ExtensionWindowSnapshot;
use super::create::CreateMethod;
use super::urls::CreateUrlList;
use super::{MAX_WINDOW_DIMENSION, OpenExtensionWindowRequest, WindowUpdatePatch};

const MAX_WINDOWS_PER_EXTENSION: usize = 16;

pub(super) struct CreateSpec<'a>(pub(super) &'a CreateMethod);

impl CreateSpec<'_> {
    pub(super) fn focused(&self) -> bool {
        self.0.focused.unwrap_or(true)
    }

    pub(super) fn window_type(&self) -> &str {
        self.0.window_type.as_deref().unwrap_or("normal")
    }

    pub(super) fn parse_urls(
        &self,
        extension_id: &str,
        active_count: usize,
    ) -> Result<Vec<String>, ExtensionApiError> {
        self.validate()?;
        if active_count >= MAX_WINDOWS_PER_EXTENSION {
            return Err(ExtensionApiError::new(
                "window_limit",
                "too many extension windows",
            ));
        }
        CreateUrlList(extension_id).parse(self.0.url.as_ref())
    }

    fn validate(&self) -> Result<(), ExtensionApiError> {
        if self.0.incognito == Some(true) {
            return Err(ExtensionApiError::new(
                "unsupported_option",
                "incognito extension windows are unavailable",
            ));
        }
        let state = self.0.state.as_deref().unwrap_or("normal");
        WindowUpdatePatch::validate_state(state)?;
        if state != "normal" && self.0.has_bounds {
            return Err(ExtensionApiError::new(
                "invalid_arguments",
                "window bounds cannot be combined with this state",
            ));
        }
        if !matches!(self.window_type(), "normal" | "popup" | "panel") {
            return Err(ExtensionApiError::new(
                "invalid_arguments",
                "extension window type is invalid",
            ));
        }
        if self.0.has_tab_id {
            return Err(ExtensionApiError::new(
                "unsupported_option",
                "moving an existing tab into an extension window is unavailable",
            ));
        }
        Ok(())
    }

    pub(super) fn build_snapshot(
        &self,
        base: Option<&ExtensionWindowSnapshot>,
        id: i32,
    ) -> ExtensionWindowSnapshot {
        let coord = |raw: Option<i64>, fallback: Option<i32>| {
            raw.and_then(|v| i32::try_from(v).ok())
                .or(fallback)
                .unwrap_or(0)
        };
        let dim = |raw: Option<i64>, fallback: Option<i32>, default: i32| {
            raw.and_then(|v| u32::try_from(v).ok())
                .filter(|v| *v > 0 && *v <= MAX_WINDOW_DIMENSION)
                .map(|v| v as i32)
                .or(fallback)
                .unwrap_or(default)
        };
        ExtensionWindowSnapshot {
            id,
            focused: self.focused(),
            left: coord(self.0.left, base.map(|w| w.left)),
            top: coord(self.0.top, base.map(|w| w.top)),
            width: dim(self.0.width, base.map(|w| w.width), 800),
            height: dim(self.0.height, base.map(|w| w.height), 600),
            incognito: false,
            window_type: self.window_type().into(),
            state: self.0.state.as_deref().unwrap_or("normal").into(),
            always_on_top: false,
        }
    }

    pub(super) fn open_request(
        &self,
        window_id: i32,
        host_window_id: Option<i32>,
        extension_id: String,
        urls: Vec<String>,
    ) -> OpenExtensionWindowRequest {
        let urls = if urls.is_empty() {
            vec![None]
        } else {
            urls.into_iter().map(Some).collect()
        };
        OpenExtensionWindowRequest {
            window_id,
            host_window_id,
            extension_id,
            urls,
            window_type: self.window_type().into(),
        }
    }
}
