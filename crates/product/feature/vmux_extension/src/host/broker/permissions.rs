use crate::protocol::ExtensionApiError;

use super::BrokerRecords;

impl BrokerRecords<'_, '_> {
    pub(super) fn required_api_permission(
        namespace: &str,
        method: &str,
    ) -> Result<Option<&'static str>, ExtensionApiError> {
        let namespace = namespace.split('.').next().unwrap_or(namespace);
        let permission = match namespace {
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
                return Err(ExtensionApiError::new(
                    "permission_policy_missing",
                    format!("{namespace}.{method} has no permission policy"),
                ));
            }
        };
        if namespace == "tabs" && matches!(method, "executeScript" | "insertCSS" | "removeCSS") {
            return Ok(Some("tabs"));
        }
        Ok(permission)
    }

    pub(super) fn requires_host_permission(namespace: &str, method: &str) -> bool {
        let namespace = namespace.split('.').next().unwrap_or(namespace);
        matches!(
            (namespace, method),
            ("cookies", _)
                | ("scripting", "executeScript" | "insertCSS" | "removeCSS")
                | (
                    "tabs",
                    "executeScript" | "insertCSS" | "removeCSS" | "captureVisibleTab"
                )
                | ("webRequest", _)
        )
    }
}
