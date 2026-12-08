use crate::protocol::{ApiRequest, ExtensionApiError};

use super::super::model::ExtensionModel;
use super::BrokerRecords;

impl BrokerRecords<'_, '_> {
    pub(super) fn request_target_urls(
        request: &ApiRequest,
        model: &ExtensionModel,
    ) -> Result<Vec<url::Url>, ExtensionApiError> {
        let mut urls = Vec::new();
        let mut tab_ids = Vec::new();
        Self::collect_request_targets(&request.arguments, &mut urls, &mut tab_ids, 0)?;
        if matches!(
            (request.namespace.as_str(), request.method.as_str()),
            ("tabs", "captureVisibleTab")
        ) {
            for tab in &model.tabs {
                if tab.active {
                    tab_ids.push(i64::from(tab.id));
                }
            }
        }
        if tab_ids.is_empty()
            && let Some(tab_id) = request.caller_context.tab_id()
        {
            tab_ids.push(tab_id);
        }
        if tab_ids.len() > 16 {
            return Err(ExtensionApiError::new(
                "invalid_request",
                "extension request references too many target tabs",
            ));
        }
        for tab_id in tab_ids {
            let Some(tab) = i32::try_from(tab_id)
                .ok()
                .and_then(|tab_id| model.tabs.iter().find(|tab| tab.id == tab_id))
            else {
                return Err(ExtensionApiError::new(
                    "host_permission_denied",
                    "extension request target tab is unavailable",
                ));
            };
            if let Ok(url) = url::Url::parse(&tab.url) {
                urls.push(url);
            }
        }
        if urls.len() > 32 {
            return Err(ExtensionApiError::new(
                "invalid_request",
                "extension request references too many target URLs",
            ));
        }
        Ok(urls)
    }

    fn collect_request_targets(
        value: &serde_json::Value,
        urls: &mut Vec<url::Url>,
        tab_ids: &mut Vec<i64>,
        depth: usize,
    ) -> Result<(), ExtensionApiError> {
        if depth >= 8 {
            return Err(ExtensionApiError::new(
                "invalid_request",
                "extension request arguments exceed maximum nesting depth",
            ));
        }
        match value {
            serde_json::Value::Array(values) => {
                for value in values {
                    Self::collect_request_targets(value, urls, tab_ids, depth + 1)?;
                }
            }
            serde_json::Value::Object(values) => {
                for (key, value) in values {
                    if matches!(key.as_str(), "url" | "documentUrl" | "originUrl") {
                        if let Some(value) = value.as_str()
                            && let Ok(url) = url::Url::parse(value)
                            && matches!(
                                url.scheme(),
                                "http" | "https" | "ws" | "wss" | "ftp" | "file"
                            )
                        {
                            if urls.len() >= 16 {
                                return Err(ExtensionApiError::new(
                                    "invalid_request",
                                    "extension request references too many target URLs",
                                ));
                            }
                            urls.push(url);
                        }
                    } else if key == "tabId" {
                        if let Some(tab_id) = value.as_i64() {
                            if tab_ids.len() >= 16 {
                                return Err(ExtensionApiError::new(
                                    "invalid_request",
                                    "extension request references too many target tabs",
                                ));
                            }
                            tab_ids.push(tab_id);
                        }
                    } else {
                        Self::collect_request_targets(value, urls, tab_ids, depth + 1)?;
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }
}
