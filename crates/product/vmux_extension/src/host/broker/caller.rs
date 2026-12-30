use crate::protocol::{ExtensionApiError, ExtensionCallerContext};

use super::super::model::ExtensionModel;

pub(super) struct ValidatedCaller<'a>(pub(super) &'a ExtensionCallerContext);

impl<'a> TryFrom<(&ExtensionModel, &str, &'a ExtensionCallerContext)> for ValidatedCaller<'a> {
    type Error = ExtensionApiError;

    fn try_from(
        (model, extension_id, caller): (&ExtensionModel, &str, &'a ExtensionCallerContext),
    ) -> Result<Self, Self::Error> {
        let context_id = match caller {
            ExtensionCallerContext::ServiceWorker { context_id, .. }
            | ExtensionCallerContext::ExtensionPage { context_id, .. }
            | ExtensionCallerContext::ContentScript { context_id, .. } => context_id.as_str(),
        };
        if caller.as_ref() != extension_id || context_id.is_empty() {
            return Err(ExtensionApiError::from((
                "invalid_context",
                "extension caller context is not authorized",
            )));
        }
        if matches!(
            caller,
            ExtensionCallerContext::ServiceWorker { .. }
                | ExtensionCallerContext::ExtensionPage { .. }
        ) && Option::<&str>::from(caller)
            .is_some_and(|url| !url.starts_with(&format!("chrome-extension://{extension_id}/")))
        {
            return Err(ExtensionApiError::from((
                "invalid_context",
                "extension caller URL does not match its extension origin",
            )));
        }
        if let ExtensionCallerContext::ExtensionPage {
            context_id,
            document_id,
            ..
        } = caller
            && context_id != document_id
        {
            return Err(ExtensionApiError::from((
                "invalid_context",
                "extension page context identity is inconsistent",
            )));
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
                .and_then(|tab_id| model.tabs.iter().find(|tab| tab.id == tab_id));
            if *frame_id < 0 || tab.is_none_or(|tab| tab.url != *url) {
                return Err(ExtensionApiError::from((
                    "invalid_context",
                    "content-script caller does not match the browser model",
                )));
            }
        }
        Ok(Self(caller))
    }
}
