use agent_client_protocol::schema::v1::{
    RequestPermissionRequest, SessionConfigKind, SessionConfigOption, SessionConfigOptionCategory,
    SessionConfigSelectOptions, SessionModeState, ToolKind,
};
use tokio::sync::oneshot;
use vmux_api::protocol::{AcpSessionConfig, AcpSessionConfigValue};

use crate::acp::AcpSessionConfigs;

#[derive(Clone)]
pub(crate) struct ApprovalDetailsQuery {
    pub(super) call_id: String,
    name: Option<String>,
    args: Option<String>,
    kind: Option<ToolKind>,
}

impl From<&RequestPermissionRequest> for ApprovalDetailsQuery {
    fn from(request: &RequestPermissionRequest) -> Self {
        Self {
            call_id: request.tool_call.tool_call_id.to_string(),
            name: request
                .tool_call
                .fields
                .title
                .as_deref()
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .map(str::to_string),
            args: request
                .tool_call
                .fields
                .raw_input
                .as_ref()
                .map(serde_json::Value::to_string),
            kind: request.tool_call.fields.kind,
        }
    }
}

impl From<&ApprovalDetailsQuery> for (String, String) {
    fn from(query: &ApprovalDetailsQuery) -> Self {
        let name = match query.kind {
            Some(ToolKind::Read) => "Read data",
            Some(ToolKind::Edit) => "Edit files",
            Some(ToolKind::Delete) => "Delete files",
            Some(ToolKind::Move) => "Move files",
            Some(ToolKind::Search) => "Search",
            Some(ToolKind::Execute) => "Execute command",
            Some(ToolKind::Think) => "Think",
            Some(ToolKind::Fetch) => "Fetch data",
            Some(ToolKind::SwitchMode) => "Switch mode",
            _ => "Use tool",
        };
        (
            name.to_string(),
            query.args.clone().unwrap_or_else(|| "{}".to_string()),
        )
    }
}

impl From<&ApprovalDetailsQuery> for Option<(String, String)> {
    fn from(query: &ApprovalDetailsQuery) -> Self {
        if query.kind.is_none() && query.args.is_none() {
            return None;
        }
        Some(<(String, String)>::from(query))
    }
}

impl ApprovalDetailsQuery {
    #[cfg(test)]
    pub(crate) fn from_request(request: &RequestPermissionRequest) -> Self {
        Self::from(request)
    }

    #[cfg(test)]
    pub(crate) fn fallback(&self) -> (String, String) {
        <(String, String)>::from(self)
    }

    pub(super) fn resolve(&self, projected: Option<(String, String)>) -> Option<(String, String)> {
        let (projected_name, projected_args) = projected.unwrap_or_default();
        let name = self
            .name
            .clone()
            .or_else(|| (!projected_name.is_empty()).then_some(projected_name))?;
        let args = self
            .args
            .clone()
            .or_else(|| (!projected_args.is_empty()).then_some(projected_args))
            .unwrap_or_else(|| "{}".to_string());
        Some((name, args))
    }
}

pub(crate) struct ApprovalDetailsRequest {
    pub(crate) query: ApprovalDetailsQuery,
    pub(crate) response: oneshot::Sender<Option<(String, String)>>,
}

struct AcpOptionEncoder<'a>(&'a SessionConfigOption);

impl From<AcpOptionEncoder<'_>> for Option<AcpSessionConfig> {
    fn from(encoder: AcpOptionEncoder<'_>) -> Self {
        let SessionConfigKind::Select(select) = &encoder.0.kind else {
            return None;
        };
        let category = encoder.0.category.as_ref().map(|category| match category {
            SessionConfigOptionCategory::Mode => "mode".to_string(),
            SessionConfigOptionCategory::Model => "model".to_string(),
            SessionConfigOptionCategory::ModelConfig => "model_config".to_string(),
            SessionConfigOptionCategory::ThoughtLevel => "thought_level".to_string(),
            SessionConfigOptionCategory::Other(value) => value.clone(),
            _ => "unknown".to_string(),
        });
        let mut values = Vec::new();
        match &select.options {
            SessionConfigSelectOptions::Ungrouped(options) => {
                for option in options {
                    values.push(AcpSessionConfigValue {
                        value: option.value.to_string(),
                        name: option.name.clone(),
                        description: option.description.clone(),
                        group: None,
                    });
                }
            }
            SessionConfigSelectOptions::Grouped(groups) => {
                for group in groups {
                    for option in &group.options {
                        values.push(AcpSessionConfigValue {
                            value: option.value.to_string(),
                            name: option.name.clone(),
                            description: option.description.clone(),
                            group: Some(group.name.clone()),
                        });
                    }
                }
            }
            _ => {}
        }
        Some(AcpSessionConfig {
            config_id: Some(encoder.0.id.to_string()),
            name: encoder.0.name.clone(),
            description: encoder.0.description.clone(),
            category,
            current_value: select.current_value.to_string(),
            values,
        })
    }
}

impl AcpSessionConfigs {
    pub(crate) fn from_acp(
        config_options: &[SessionConfigOption],
        legacy: Option<&SessionModeState>,
    ) -> Self {
        let mut configs: Vec<AcpSessionConfig> = Vec::new();
        for config in config_options {
            if let Some(encoded) = Option::<AcpSessionConfig>::from(AcpOptionEncoder(config)) {
                configs.push(encoded);
            }
        }
        let has_mode = configs
            .iter()
            .any(|config| config.category.as_deref() == Some("mode"));
        if !has_mode && let Some(legacy) = legacy {
            let mut mode_values = Vec::with_capacity(legacy.available_modes.len());
            for mode in &legacy.available_modes {
                mode_values.push(AcpSessionConfigValue {
                    value: mode.id.to_string(),
                    name: mode.name.clone(),
                    description: mode.description.clone(),
                    group: None,
                });
            }
            configs.push(AcpSessionConfig {
                config_id: None,
                name: "Mode".to_string(),
                description: None,
                category: Some("mode".to_string()),
                current_value: legacy.current_mode_id.to_string(),
                values: mode_values,
            });
        }
        Self(configs)
    }
}
