use crate::protocol::{ApiRequest, ExtensionApiError};

pub(super) struct ApiPermissionCheck {
    pub(super) required_permission: Option<&'static str>,
    pub(super) requires_host_permission: bool,
}

impl TryFrom<&ApiRequest> for ApiPermissionCheck {
    type Error = ExtensionApiError;

    fn try_from(request: &ApiRequest) -> Result<Self, Self::Error> {
        let namespace = request
            .namespace
            .split('.')
            .next()
            .unwrap_or(request.namespace.as_str());
        let method = request.method.as_str();
        let mut required_permission = match namespace {
            "runtime" | "tabs" | "windows" | "action" | "commands" => None,
            "bookmarks" => Some("bookmarks"),
            "browsingData" => Some("browsingData"),
            "contentSettings" => Some("contentSettings"),
            "contextMenus" => Some("contextMenus"),
            "cookies" => Some("cookies"),
            "debugger" => Some("debugger"),
            "declarativeNetRequest" => Some("declarativeNetRequest"),
            "downloads" => Some("downloads"),
            "geolocation" => Some("geolocation"),
            "history" => Some("history"),
            "idle" => Some("idle"),
            "management" => Some("management"),
            "nativeMessaging" => Some("nativeMessaging"),
            "notifications" => Some("notifications"),
            "sessions" => Some("sessions"),
            "storage" => Some("storage"),
            "topSites" => Some("topSites"),
            "webNavigation" => Some("webNavigation"),
            "webRequest" => Some("webRequest"),
            "scripting" => Some("scripting"),
            _ => {
                return Err(ExtensionApiError::from((
                    "permission_policy_missing",
                    format!("{namespace}.{method} has no permission policy"),
                )));
            }
        };
        if namespace == "tabs" && matches!(method, "executeScript" | "insertCSS" | "removeCSS") {
            required_permission = Some("tabs");
        }
        let requires_host_permission = matches!(
            (namespace, method),
            ("cookies", _)
                | ("scripting", "executeScript" | "insertCSS" | "removeCSS")
                | (
                    "tabs",
                    "executeScript" | "insertCSS" | "removeCSS" | "captureVisibleTab"
                )
                | ("webRequest", _)
        );
        Ok(Self {
            required_permission,
            requires_host_permission,
        })
    }
}
