use crate::protocol::{ApiRequest, ExtensionApiError};

use super::super::bridge::{BridgeAuthorization, ExtensionBridge, ExtensionBridgeServer};
use super::super::model::ExtensionModel;
use super::{BridgeOrder, BrokerRecords, ExtensionEnvironment};

impl BrokerRecords<'_, '_> {
    pub(super) fn authorize_api_request(
        server: &ExtensionBridgeServer,
        extension_id: &str,
        request: &ApiRequest,
        model: &ExtensionModel,
    ) -> Result<(), ExtensionApiError> {
        Self::validate_caller_context(extension_id, &request.caller_context, model)?;
        if request.request_id.is_empty() || request.request_id.len() > 128 {
            return Err(ExtensionApiError::new(
                "invalid_request",
                "extension request id is invalid",
            ));
        }
        let authorization = ExtensionBridge(server)
            .authorization(extension_id)
            .ok_or_else(|| {
                ExtensionApiError::new(
                    "permission_denied",
                    "extension authorization is unavailable",
                )
            })?;
        if request.namespace == BridgeOrder::CONFORMANCE_NAMESPACE {
            if ExtensionEnvironment::conformance_enabled() && authorization.conformance {
                return Ok(());
            }
            return Err(ExtensionApiError::new(
                "permission_denied",
                "reserved conformance API is not authorized for this extension",
            ));
        }
        if let Some(permission) =
            Self::required_api_permission(&request.namespace, &request.method)?
            && !authorization.permissions.contains(permission)
        {
            return Err(ExtensionApiError::new(
                "permission_denied",
                format!("{} requires the {permission} permission", request.namespace),
            ));
        }
        if Self::requires_host_permission(&request.namespace, &request.method) {
            Self::verify_host_permissions(authorization, request, model)?;
        }
        Ok(())
    }

    fn verify_host_permissions(
        authorization: &BridgeAuthorization,
        request: &ApiRequest,
        model: &ExtensionModel,
    ) -> Result<(), ExtensionApiError> {
        if authorization.host_permissions.is_empty() {
            return Err(ExtensionApiError::new(
                "host_permission_denied",
                format!(
                    "{}.{} requires a host permission",
                    request.namespace, request.method
                ),
            ));
        }
        let urls = Self::request_target_urls(request, model)?;
        if urls.is_empty() {
            return Err(ExtensionApiError::new(
                "host_permission_denied",
                format!(
                    "{}.{} target host could not be resolved",
                    request.namespace, request.method
                ),
            ));
        }
        if urls.iter().any(|url| {
            url.scheme() == "file"
                || !authorization
                    .host_permissions
                    .iter()
                    .take(64)
                    .any(|pattern| pattern.matches(url))
        }) {
            return Err(ExtensionApiError::new(
                "host_permission_denied",
                format!(
                    "{}.{} is not allowed for the requested host",
                    request.namespace, request.method
                ),
            ));
        }
        Ok(())
    }
}
