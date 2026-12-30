use crate::protocol::ExtensionApiError;

use super::super::model::ExtensionWindowSnapshot;
use super::create::CreateMethod;
use super::urls::{CreateUrlList, ParsedCreateUrls};
use super::{MAX_WINDOW_DIMENSION, OpenExtensionWindowRequest, ValidWindowState};

const MAX_WINDOWS_PER_EXTENSION: usize = 16;

pub(super) struct CreateWindowPlan<'a> {
    pub(super) focused: bool,
    pub(super) window_type: &'a str,
    pub(super) urls: Vec<String>,
    pub(super) window: ExtensionWindowSnapshot,
    pub(super) open_request: OpenExtensionWindowRequest,
}

impl<'a>
    TryFrom<(
        &'a CreateMethod,
        &'a str,
        usize,
        Option<&'a ExtensionWindowSnapshot>,
        i32,
    )> for CreateWindowPlan<'a>
{
    type Error = ExtensionApiError;

    fn try_from(
        (method, extension_id, active_count, base, id): (
            &'a CreateMethod,
            &'a str,
            usize,
            Option<&'a ExtensionWindowSnapshot>,
            i32,
        ),
    ) -> Result<Self, Self::Error> {
        if method.incognito == Some(true) {
            return Err(ExtensionApiError::from((
                "unsupported_option",
                "incognito extension windows are unavailable",
            )));
        }
        let state = method.state.as_deref().unwrap_or("normal");
        <()>::try_from(ValidWindowState(state))?;
        if state != "normal" && method.has_bounds {
            return Err(ExtensionApiError::from((
                "invalid_arguments",
                "window bounds cannot be combined with this state",
            )));
        }
        let window_type = method.window_type.as_deref().unwrap_or("normal");
        if !matches!(window_type, "normal" | "popup" | "panel") {
            return Err(ExtensionApiError::from((
                "invalid_arguments",
                "extension window type is invalid",
            )));
        }
        if method.has_tab_id {
            return Err(ExtensionApiError::from((
                "unsupported_option",
                "moving an existing tab into an extension window is unavailable",
            )));
        }
        if active_count >= MAX_WINDOWS_PER_EXTENSION {
            return Err(ExtensionApiError::from((
                "window_limit",
                "too many extension windows",
            )));
        }
        let urls =
            ParsedCreateUrls::try_from((CreateUrlList(extension_id), method.url.as_ref()))?.0;
        let focused = method.focused.unwrap_or(true);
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
        let window = ExtensionWindowSnapshot {
            id,
            focused,
            left: coord(method.left, base.map(|w| w.left)),
            top: coord(method.top, base.map(|w| w.top)),
            width: dim(method.width, base.map(|w| w.width), 800),
            height: dim(method.height, base.map(|w| w.height), 600),
            incognito: false,
            window_type: window_type.into(),
            state: state.into(),
            always_on_top: false,
        };
        let open_urls = if urls.is_empty() {
            vec![None]
        } else {
            urls.iter().cloned().map(Some).collect()
        };
        let open_request = OpenExtensionWindowRequest {
            window_id: id,
            host_window_id: base.map(|w| w.id),
            extension_id: extension_id.to_string(),
            urls: open_urls,
            window_type: window_type.into(),
        };
        Ok(Self {
            focused,
            window_type,
            urls,
            window,
            open_request,
        })
    }
}
