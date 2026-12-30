use crate::protocol::{ApiRequest, ExtensionApiError};

use super::super::bridge::BridgeAuthorization;
use super::super::model::ExtensionModel;
use super::CONFORMANCE_NAMESPACE;
use super::caller::ValidatedCaller;
use super::permissions::ApiPermissionCheck;
use super::targets::TargetCollector;

#[derive(Clone, Copy)]
pub(super) struct AuthorizedRequest;

impl
    TryFrom<(
        &ExtensionModel,
        Option<&BridgeAuthorization>,
        &str,
        &ApiRequest,
        bool,
    )> for AuthorizedRequest
{
    type Error = ExtensionApiError;

    fn try_from(
        (model, authorization, extension_id, request, conformance_enabled): (
            &ExtensionModel,
            Option<&BridgeAuthorization>,
            &str,
            &ApiRequest,
            bool,
        ),
    ) -> Result<Self, Self::Error> {
        ValidatedCaller::try_from((model, extension_id, &request.caller_context))?;
        if request.request_id.is_empty() || request.request_id.len() > 128 {
            return Err(ExtensionApiError::from((
                "invalid_request",
                "extension request id is invalid",
            )));
        }
        let authorization = authorization.ok_or_else(|| {
            ExtensionApiError::from((
                "permission_denied",
                "extension authorization is unavailable",
            ))
        })?;
        if request.namespace == CONFORMANCE_NAMESPACE {
            if conformance_enabled && authorization.conformance {
                return Ok(Self);
            }
            return Err(ExtensionApiError::from((
                "permission_denied",
                "reserved conformance API is not authorized for this extension",
            )));
        }
        let check = ApiPermissionCheck::try_from(request)?;
        if let Some(permission) = check.required_permission
            && !authorization.permissions.contains(permission)
        {
            return Err(ExtensionApiError::from((
                "permission_denied",
                format!("{} requires the {permission} permission", request.namespace),
            )));
        }
        if check.requires_host_permission {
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
            return Err(ExtensionApiError::from((
                "host_permission_denied",
                format!(
                    "{}.{} requires a host permission",
                    request.namespace, request.method
                ),
            )));
        }
        let urls = TargetCollector::try_from((model, request))?.urls;
        if urls.is_empty() {
            return Err(ExtensionApiError::from((
                "host_permission_denied",
                format!(
                    "{}.{} target host could not be resolved",
                    request.namespace, request.method
                ),
            )));
        }
        if urls.iter().any(|url| {
            url.scheme() == "file"
                || !authorization
                    .host_permissions
                    .iter()
                    .any(|pattern| pattern == url)
        }) {
            return Err(ExtensionApiError::from((
                "host_permission_denied",
                format!(
                    "{}.{} is not allowed for the requested host",
                    request.namespace, request.method
                ),
            )));
        }
        Ok(Self)
    }
}
