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

impl ApprovalDetailsQuery {
    pub(crate) fn from_request(request: &RequestPermissionRequest) -> Self {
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

    pub(crate) fn fallback_if_identified(&self) -> Option<(String, String)> {
        if self.kind.is_none() && self.args.is_none() {
            return None;
        }
        Some(self.fallback())
    }

    pub(crate) fn fallback(&self) -> (String, String) {
        let name = match self.kind {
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
            self.args.clone().unwrap_or_else(|| "{}".to_string()),
        )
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

impl AcpOptionEncoder<'_> {
    fn category_name(category: &SessionConfigOptionCategory) -> String {
        match category {
            SessionConfigOptionCategory::Mode => "mode".to_string(),
            SessionConfigOptionCategory::Model => "model".to_string(),
            SessionConfigOptionCategory::ModelConfig => "model_config".to_string(),
            SessionConfigOptionCategory::ThoughtLevel => "thought_level".to_string(),
            SessionConfigOptionCategory::Other(value) => value.clone(),
            _ => "unknown".to_string(),
        }
    }

    fn options(options: &SessionConfigSelectOptions) -> Vec<AcpSessionConfigValue> {
        let mut values = Vec::new();
        match options {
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
        values
    }

    fn encode(&self) -> Option<AcpSessionConfig> {
        let SessionConfigKind::Select(select) = &self.0.kind else {
            return None;
        };
        Some(AcpSessionConfig {
            config_id: Some(self.0.id.to_string()),
            name: self.0.name.clone(),
            description: self.0.description.clone(),
            category: self.0.category.as_ref().map(Self::category_name),
            current_value: select.current_value.to_string(),
            values: Self::options(&select.options),
        })
    }
}

impl AcpSessionConfigs {
    pub(crate) fn from_acp(
        config_options: &[SessionConfigOption],
        legacy: Option<&SessionModeState>,
    ) -> Self {
        let mut configs = Vec::new();
        for config in config_options {
            if let Some(encoded) = AcpOptionEncoder(config).encode() {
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
