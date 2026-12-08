use crate::protocol::{ApiRequest, ExtensionApiError};

use super::super::model::ExtensionModel;
use super::BrokerRecords;

struct TargetCollector {
    urls: Vec<url::Url>,
    tab_ids: Vec<i64>,
}

impl TargetCollector {
    fn collect(
        &mut self,
        value: &serde_json::Value,
        depth: usize,
    ) -> Result<(), ExtensionApiError> {
        if depth >= 8 {
            return Err(ExtensionApiError::new(
                "invalid_request",
                "request depth exceeded",
            ));
        }
        match value {
            serde_json::Value::Array(values) => {
                for value in values {
                    self.collect(value, depth + 1)?;
                }
            }
            serde_json::Value::Object(values) => {
                for (key, value) in values {
                    if matches!(key.as_str(), "url" | "documentUrl" | "originUrl") {
                        if let Some(raw) = value.as_str() {
                            let url = url::Url::parse(raw)
                                .ok()
                                .filter(|u| {
                                    matches!(
                                        u.scheme(),
                                        "http" | "https" | "ws" | "wss" | "ftp" | "file"
                                    )
                                })
                                .ok_or_else(|| {
                                    ExtensionApiError::new(
                                        "host_permission_denied",
                                        "extension request target URL is not permitted",
                                    )
                                })?;
                            if self.urls.len() >= 16 {
                                return Err(ExtensionApiError::new(
                                    "invalid_request",
                                    "too many target URLs",
                                ));
                            }
                            self.urls.push(url);
                        }
                    } else if key == "tabId" {
                        if let Some(tab_id) = value.as_i64() {
                            if self.tab_ids.len() >= 16 {
                                return Err(ExtensionApiError::new(
                                    "invalid_request",
                                    "too many target tabs",
                                ));
                            }
                            self.tab_ids.push(tab_id);
                        }
                    } else {
                        self.collect(value, depth + 1)?;
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }
}

impl BrokerRecords<'_, '_> {
    pub(super) fn request_target_urls(
        request: &ApiRequest,
        model: &ExtensionModel,
    ) -> Result<Vec<url::Url>, ExtensionApiError> {
        let mut collected = TargetCollector {
            urls: Vec::new(),
            tab_ids: Vec::new(),
        };
        collected.collect(&request.arguments, 0)?;
        let TargetCollector {
            mut urls,
            mut tab_ids,
        } = collected;
        if matches!(
            (request.namespace.as_str(), request.method.as_str()),
            ("tabs", "executeScript" | "insertCSS" | "removeCSS")
        ) {
            if let Some(tab_id) = request.argument(0).and_then(serde_json::Value::as_i64) {
                tab_ids.push(tab_id);
            } else {
                for tab in &model.tabs {
                    if tab.active {
                        tab_ids.push(i64::from(tab.id));
                    }
                }
            }
        }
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
                "too many target tabs",
            ));
        }
        for tab_id in tab_ids {
            let Some(tab) = i32::try_from(tab_id)
                .ok()
                .and_then(|id| model.tabs.iter().find(|tab| tab.id == id))
            else {
                return Err(ExtensionApiError::new(
                    "host_permission_denied",
                    "extension request target tab is unavailable",
                ));
            };
            let url = url::Url::parse(&tab.url).map_err(|_| {
                ExtensionApiError::new(
                    "host_permission_denied",
                    "extension request target tab URL is unavailable",
                )
            })?;
            urls.push(url);
        }
        if urls.len() > 32 {
            return Err(ExtensionApiError::new(
                "invalid_request",
                "too many target URLs",
            ));
        }
        Ok(urls)
    }
}
