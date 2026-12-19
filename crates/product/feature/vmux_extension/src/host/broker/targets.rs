use crate::protocol::{ApiRequest, ExtensionApiError};

use super::super::model::ExtensionModel;

struct UrlTargets<'a>(&'a mut Vec<url::Url>);

impl UrlTargets<'_> {
    fn push_url(&mut self, raw: &str) -> Result<(), ExtensionApiError> {
        let url = url::Url::parse(raw)
            .ok()
            .filter(|u| matches!(u.scheme(), "http" | "https" | "ws" | "wss" | "ftp" | "file"))
            .ok_or_else(|| {
                ExtensionApiError::new(
                    "host_permission_denied",
                    "extension request target URL is not permitted",
                )
            })?;
        if self.0.len() >= 16 {
            return Err(ExtensionApiError::new(
                "invalid_request",
                "too many target URLs",
            ));
        }
        self.0.push(url);
        Ok(())
    }

    fn push_domain(&mut self, raw: &str) -> Result<(), ExtensionApiError> {
        let host = raw.strip_prefix('.').unwrap_or(raw);
        let invalid = host.is_empty()
            || host.starts_with('.')
            || host.chars().any(|ch| {
                ch.is_control() || matches!(ch, '/' | '\\' | '@' | ':' | '?' | '#' | ' ' | '\t')
            });
        if invalid {
            return Err(ExtensionApiError::new(
                "host_permission_denied",
                "extension request target domain is not permitted",
            ));
        }
        self.push_url(&format!("https://{host}/"))?;
        self.push_url(&format!("http://{host}/"))
    }
}

pub(super) struct TargetCollector {
    pub(super) urls: Vec<url::Url>,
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
                        let raw = value.as_str().ok_or_else(|| {
                            ExtensionApiError::new(
                                "host_permission_denied",
                                "extension request target URL is not permitted",
                            )
                        })?;
                        UrlTargets(&mut self.urls).push_url(raw)?;
                    } else if key == "domain" {
                        let raw = value.as_str().ok_or_else(|| {
                            ExtensionApiError::new(
                                "host_permission_denied",
                                "extension request target domain is not permitted",
                            )
                        })?;
                        UrlTargets(&mut self.urls).push_domain(raw)?;
                    } else if key == "urls" {
                        let entries = value.as_array().ok_or_else(|| {
                            ExtensionApiError::new(
                                "host_permission_denied",
                                "extension request target URLs are not permitted",
                            )
                        })?;
                        for entry in entries {
                            let raw = entry.as_str().ok_or_else(|| {
                                ExtensionApiError::new(
                                    "host_permission_denied",
                                    "extension request target URL is not permitted",
                                )
                            })?;
                            UrlTargets(&mut self.urls).push_url(raw)?;
                        }
                    } else if key == "tabId" {
                        let tab_id = value.as_i64().ok_or_else(|| {
                            ExtensionApiError::new(
                                "host_permission_denied",
                                "extension request target tab is unavailable",
                            )
                        })?;
                        if self.tab_ids.len() >= 16 {
                            return Err(ExtensionApiError::new(
                                "invalid_request",
                                "too many target tabs",
                            ));
                        }
                        self.tab_ids.push(tab_id);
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

impl TryFrom<(&ExtensionModel, &ApiRequest)> for TargetCollector {
    type Error = ExtensionApiError;

    fn try_from((model, request): (&ExtensionModel, &ApiRequest)) -> Result<Self, Self::Error> {
        let mut collected = Self {
            urls: Vec::new(),
            tab_ids: Vec::new(),
        };
        collected.collect(&request.arguments, 0)?;
        let Self {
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
        if urls.is_empty()
            && tab_ids.is_empty()
            && matches!(request.namespace.as_str(), "tabs" | "scripting")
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
        for tab_id in &tab_ids {
            let Some(tab) = i32::try_from(*tab_id)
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
        Ok(Self { urls, tab_ids })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::model::ExtensionTabSnapshot;
    use crate::protocol::ExtensionCallerContext;

    #[test]
    fn cookies_and_web_request_do_not_inherit_caller_tab_and_reject_malformed_targets() {
        let model = ExtensionModel {
            tabs: vec![ExtensionTabSnapshot {
                id: 1,
                window_id: 1,
                index: 0,
                url: "https://allowed.example/page".into(),
                title: "Allowed".into(),
                active: true,
                highlighted: true,
                pinned: false,
                status: "complete".into(),
            }],
            ..ExtensionModel::default()
        };
        let caller = ExtensionCallerContext::ContentScript {
            extension_id: "ext".into(),
            context_id: "doc".into(),
            url: "https://allowed.example/page".into(),
            tab_id: 1,
            frame_id: 0,
            document_id: Some("doc".into()),
        };
        let make = |namespace: &str, method: &str, arguments: serde_json::Value| ApiRequest {
            request_id: "r".into(),
            namespace: namespace.into(),
            method: method.into(),
            arguments,
            caller_context: caller.clone(),
        };

        let domain_urls = TargetCollector::try_from((
            &model,
            &make(
                "cookies",
                "getAll",
                serde_json::json!([{ "domain": ".secret.example" }]),
            ),
        ))
        .unwrap()
        .urls;
        assert_eq!(domain_urls.len(), 2);
        assert!(
            domain_urls
                .iter()
                .all(|url| url.host_str() == Some("secret.example"))
        );

        let empty_cookies = TargetCollector::try_from((
            &model,
            &make("cookies", "getAll", serde_json::json!([{}])),
        ))
        .unwrap()
        .urls;
        assert!(empty_cookies.is_empty());

        let web_req = TargetCollector::try_from((
            &model,
            &make(
                "webRequest",
                "onBeforeRequest",
                serde_json::json!([{ "urls": ["https://secret.example/*"] }]),
            ),
        ))
        .unwrap()
        .urls;
        assert_eq!(web_req.len(), 1);
        assert_eq!(web_req[0].host_str(), Some("secret.example"));

        assert_eq!(
            TargetCollector::try_from((
                &model,
                &make(
                    "cookies",
                    "get",
                    serde_json::json!([{ "url": ["https://secret.example/"] }]),
                ),
            ))
            .err()
            .unwrap()
            .code,
            "host_permission_denied"
        );
        assert_eq!(
            TargetCollector::try_from((
                &model,
                &make(
                    "scripting",
                    "executeScript",
                    serde_json::json!([{ "target": { "tabId": "2" } }]),
                ),
            ))
            .err()
            .unwrap()
            .code,
            "host_permission_denied"
        );
    }
}
