use crate::protocol::{ApiRequest, ApiResponse, BridgeServerMessage, ExtensionApiError};

use super::super::capability::{
    CapabilityIndex, CapabilityKind, CapabilityMatrix, CapabilityStatus,
};
use super::{BrokerRecords, ExtensionEnvironment};

impl BrokerRecords<'_, '_> {
    pub(super) fn unsupported_capability_response(
        matrix: &CapabilityMatrix,
        request: &ApiRequest,
    ) -> BridgeServerMessage {
        let member = format!("{}.{}", request.namespace, request.method);
        let index = CapabilityIndex(matrix);
        let Some(capability) = index.lookup(
            ExtensionEnvironment::platform(),
            &request.namespace,
            &request.method,
            CapabilityKind::Method,
        ) else {
            return BridgeServerMessage::Response(ApiResponse::failure(
                request.request_id.clone(),
                ExtensionApiError::new(
                    "unsupported_api",
                    format!(
                        "{member} is not listed for Chromium {} on {}",
                        matrix.chromium_major,
                        ExtensionEnvironment::platform()
                    ),
                ),
            ));
        };
        let (code, status) = match &capability.status {
            CapabilityStatus::Untested => ("unsupported_api", "Untested".to_string()),
            CapabilityStatus::Unsupported { reason } => {
                ("unsupported_api", format!("Unsupported: {reason}"))
            }
            CapabilityStatus::Native => ("native_api_not_bridged", "Native".to_string()),
            CapabilityStatus::Bridged => ("bridge_handler_missing", "Bridged".to_string()),
        };
        BridgeServerMessage::Response(ApiResponse::failure(
            request.request_id.clone(),
            ExtensionApiError::new(
                code,
                format!(
                    "{member} is {status} for Chromium {} on {}",
                    matrix.chromium_major,
                    ExtensionEnvironment::platform()
                ),
            ),
        ))
    }

    pub(super) fn create_page_request(
        request: &ApiRequest,
    ) -> Result<vmux_layout::stack::OpenRequest, ExtensionApiError> {
        let create_info = request
            .arguments
            .as_array()
            .and_then(|arguments| arguments.first())
            .unwrap_or(&request.arguments);
        let url = create_info
            .get("url")
            .and_then(|url| match url {
                serde_json::Value::String(url) => Some(url.as_str()),
                serde_json::Value::Array(urls) => urls.first().and_then(serde_json::Value::as_str),
                _ => None,
            })
            .filter(|url| !url.is_empty());
        let Some(url) = url else {
            return Ok(vmux_layout::stack::OpenRequest {
                url: None,
                policy: vmux_layout::stack::OpenPolicy::ReplaceStartup,
            });
        };
        let extension_id = request.caller_context.extension_id();
        let parsed = url::Url::parse(url)
            .or_else(|_| url::Url::parse(&format!("chrome-extension://{extension_id}/"))?.join(url))
            .map_err(|_| ExtensionApiError::new("invalid_url", "extension page URL is invalid"))?;
        match parsed.scheme() {
            "http" | "https" => {}
            "chrome-extension" if parsed.host_str() == Some(extension_id) => {}
            _ => {
                return Err(ExtensionApiError::new(
                    "invalid_url",
                    "extension page URL uses an unsupported scheme",
                ));
            }
        }
        Ok(vmux_layout::stack::OpenRequest {
            url: Some(parsed.to_string()),
            policy: vmux_layout::stack::OpenPolicy::ReplaceStartup,
        })
    }
}
