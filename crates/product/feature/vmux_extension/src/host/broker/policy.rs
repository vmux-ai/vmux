use crate::protocol::{ApiRequest, ExtensionApiError};

use super::super::bridge::{BridgeAuthorization, ExtensionBridge, ExtensionBridgeServer};
use super::super::model::ExtensionModel;
use super::caller::ValidatedCaller;
use super::permissions::ApiPermissionCheck;
use super::targets::TargetCollector;
use super::{CONFORMANCE_NAMESPACE, ExtensionEnvironment};

#[derive(Clone, Copy)]
pub(super) struct AuthorizedRequest;

impl TryFrom<(&ExtensionModel, &ExtensionBridgeServer, &str, &ApiRequest)> for AuthorizedRequest {
    type Error = ExtensionApiError;

    fn try_from(
        (model, server, extension_id, request): (
            &ExtensionModel,
            &ExtensionBridgeServer,
            &str,
            &ApiRequest,
        ),
    ) -> Result<Self, Self::Error> {
        ValidatedCaller::try_from((model, extension_id, &request.caller_context))?;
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
        if request.namespace == CONFORMANCE_NAMESPACE {
            if ExtensionEnvironment::conformance_enabled() && authorization.conformance {
                return Ok(Self);
            }
            return Err(ExtensionApiError::new(
                "permission_denied",
                "reserved conformance API is not authorized for this extension",
            ));
        }
        let check = ApiPermissionCheck(request);
        if let Some(permission) = check.required_permission()?
            && !authorization.permissions.contains(permission)
        {
            return Err(ExtensionApiError::new(
                "permission_denied",
                format!("{} requires the {permission} permission", request.namespace),
            ));
        }
        if check.requires_host_permission() {
            AuthorizedHostPermissions::try_from((model, authorization, request))?;
        }
        Ok(Self)
    }
}

#[derive(Clone, Copy)]
struct AuthorizedHostPermissions;

impl TryFrom<(&ExtensionModel, &BridgeAuthorization, &ApiRequest)> for AuthorizedHostPermissions {
    type Error = ExtensionApiError;

    fn try_from(
        (model, authorization, request): (&ExtensionModel, &BridgeAuthorization, &ApiRequest),
    ) -> Result<Self, Self::Error> {
        if authorization.host_permissions.is_empty() {
            return Err(ExtensionApiError::new(
                "host_permission_denied",
                format!(
                    "{}.{} requires a host permission",
                    request.namespace, request.method
                ),
            ));
        }
        let urls = TargetCollector::try_from((model, request))?.urls;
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
        Ok(Self)
    }
}
