use crate::protocol::{ApiRequest, ExtensionApiError};

use super::super::capability::{
    CapabilityIndex, CapabilityKind, CapabilityMatrix, CapabilityStatus,
};
use super::ExtensionEnvironment;

pub(crate) struct CapabilityFallback<'a>(pub(crate) &'a CapabilityMatrix);

impl CapabilityFallback<'_> {
    pub(crate) fn error(&self, request: &ApiRequest) -> ExtensionApiError {
        let member = format!("{}.{}", request.namespace, request.method);
        let index = CapabilityIndex(self.0);
        let Some(capability) = index.lookup(
            ExtensionEnvironment::platform(),
            &request.namespace,
            &request.method,
            CapabilityKind::Method,
        ) else {
            return ExtensionApiError::new(
                "unsupported_api",
                format!(
                    "{member} is not listed for Chromium {} on {}",
                    self.0.chromium_major,
                    ExtensionEnvironment::platform()
                ),
            );
        };
        let (code, status) = match &capability.status {
            CapabilityStatus::Untested => ("unsupported_api", "Untested".to_string()),
            CapabilityStatus::Unsupported { reason } => {
                ("unsupported_api", format!("Unsupported: {reason}"))
            }
            CapabilityStatus::Native => ("native_api_not_bridged", "Native".to_string()),
            CapabilityStatus::Bridged => ("bridge_handler_missing", "Bridged".to_string()),
        };
        ExtensionApiError::new(
            code,
            format!(
                "{member} is {status} for Chromium {} on {}",
                self.0.chromium_major,
                ExtensionEnvironment::platform()
            ),
        )
    }
}
