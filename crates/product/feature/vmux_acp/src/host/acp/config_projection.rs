use bevy_ecs::prelude::{ChildOf, Entity, Query};
use bevy_ecs::system::SystemParam;
use vmux_api::protocol::{AcpModeOption, AcpSessionConfig};
use vmux_session::event::{ModeState, ModelOptionEntry, ModelState};
use vmux_session::{AgentId, Session};

use crate::host::runtime::{
    AcpSessionConfigState, InitialAcpSessionConfig, PendingAcpSessionConfig,
};

#[derive(SystemParam)]
pub(super) struct AcpConfigProjection<'w, 's> {
    sessions: Query<
        'w,
        's,
        (&'static AgentId, Option<&'static AcpSessionConfigState>),
        bevy_ecs::prelude::With<Session>,
    >,
    pending: Query<'w, 's, (&'static ChildOf, &'static PendingAcpSessionConfig)>,
    initial: Query<'w, 's, (&'static ChildOf, &'static InitialAcpSessionConfig)>,
}

pub struct AcpSessionConfigStateOps<'a>(pub &'a AcpSessionConfigState);

impl<'a> AcpSessionConfigStateOps<'a> {
    pub fn category(&self, category: &str) -> Option<&'a AcpSessionConfig> {
        self.0
            .configs
            .iter()
            .find(|config| config.category.as_deref() == Some(category))
    }

    pub fn display_name<'b>(config: &'b AcpSessionConfig, value: &'b str) -> &'b str {
        config
            .values
            .iter()
            .find(|option| option.value == value)
            .map(|option| option.name.as_str())
            .unwrap_or(value)
    }
}

impl AcpConfigProjection<'_, '_> {
    pub(super) fn display_value<'a>(
        &'a self,
        session: Entity,
        config: &'a AcpSessionConfig,
    ) -> &'a str {
        self.pending
            .iter()
            .find(|(parent, pending)| {
                parent.parent() == session && pending.config_id == config.config_id
            })
            .map(|(_, pending)| pending.value.as_str())
            .unwrap_or(&config.current_value)
    }

    pub(super) fn display_name<'a>(
        &'a self,
        session: Entity,
        config: &'a AcpSessionConfig,
    ) -> &'a str {
        AcpSessionConfigStateOps::display_name(config, self.display_value(session, config))
    }

    pub(super) fn initial_value<'a>(
        &'a self,
        session: Entity,
        config: &'a AcpSessionConfig,
    ) -> &'a str {
        self.initial
            .iter()
            .find(|(parent, initial)| {
                parent.parent() == session && initial.config_id == config.config_id
            })
            .map(|(_, initial)| initial.value.as_str())
            .unwrap_or(&config.current_value)
    }

    pub(super) fn get(&self, entity: Entity) -> Option<(ModelState, ModeState)> {
        let (agent_id, configs) = self.sessions.get(entity).ok()?;
        let agent_key = agent_id.0.as_str();
        let model = match configs {
            None => ModelState {
                agent_key: agent_key.to_string(),
                ..Default::default()
            },
            Some(configs) => {
                let mut state = ModelState {
                    agent_key: agent_key.to_string(),
                    ..Default::default()
                };
                if let Some(model) = AcpSessionConfigStateOps(configs).category("model") {
                    state.current_model_id = self.display_value(entity, model).to_string();
                    state.current_model_name = self.display_name(entity, model).to_string();
                    state.default_model_id = self.initial_value(entity, model).to_string();
                    state.models = model
                        .values
                        .iter()
                        .map(|option| ModelOptionEntry {
                            id: option.value.clone(),
                            name: option.name.clone(),
                            description: option.description.clone().unwrap_or_default(),
                        })
                        .collect();
                }
                if let Some(thought) = AcpSessionConfigStateOps(configs).category("thought_level") {
                    state.effort_current = self.display_value(entity, thought).to_string();
                    state.effort_default = self.initial_value(entity, thought).to_string();
                    state.effort_levels = thought
                        .values
                        .iter()
                        .map(|option| option.value.clone())
                        .collect();
                }
                state
            }
        };
        let mode =
            match configs.and_then(|configs| AcpSessionConfigStateOps(configs).category("mode")) {
                Some(mode) => ModeState {
                    current_mode_id: self.display_value(entity, mode).to_string(),
                    modes: mode
                        .values
                        .iter()
                        .map(|option| AcpModeOption {
                            id: option.value.clone(),
                            name: option.name.clone(),
                            description: option.description.clone(),
                        })
                        .collect(),
                },
                None => ModeState::default(),
            };
        Some((model, mode))
    }
}
