use crate::protocol::{ExtensionApiError, ExtensionCallerContext};

use super::super::model::ExtensionModel;

pub(super) struct CallerContextCheck<'a>(pub(super) &'a ExtensionModel);

impl CallerContextCheck<'_> {
    pub(super) fn validate<'a>(
        &self,
        extension_id: &str,
        caller: &'a ExtensionCallerContext,
    ) -> Result<&'a ExtensionCallerContext, ExtensionApiError> {
        if caller.extension_id() != extension_id || caller.context_id().is_empty() {
            return Err(ExtensionApiError::new(
                "invalid_context",
                "extension caller context is not authorized",
            ));
        }
        if matches!(
            caller,
            ExtensionCallerContext::ServiceWorker { .. }
                | ExtensionCallerContext::ExtensionPage { .. }
        ) && caller
            .url()
            .is_some_and(|url| !url.starts_with(&format!("chrome-extension://{extension_id}/")))
        {
            return Err(ExtensionApiError::new(
                "invalid_context",
                "extension caller URL does not match its extension origin",
            ));
        }
        if let ExtensionCallerContext::ExtensionPage {
            context_id,
            document_id,
            ..
        } = caller
            && context_id != document_id
        {
            return Err(ExtensionApiError::new(
                "invalid_context",
                "extension page context identity is inconsistent",
            ));
        }
        if let ExtensionCallerContext::ContentScript {
            url,
            tab_id,
            frame_id,
            ..
        } = caller
        {
            let tab = i32::try_from(*tab_id)
                .ok()
                .and_then(|tab_id| self.0.tabs.iter().find(|tab| tab.id == tab_id));
            if *frame_id < 0 || tab.is_none_or(|tab| tab.url != *url) {
                return Err(ExtensionApiError::new(
                    "invalid_context",
                    "content-script caller does not match the browser model",
                ));
            }
        }
        Ok(caller)
    }
}
