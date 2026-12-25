use bevy_ecs::prelude::{ChildOf, Entity, Query};
use bevy_ecs::system::SystemParam;
use vmux_api::protocol::{AcpModeOption, AcpSessionConfig};
use vmux_ecs::session::event::{ModeState, ModelOptionEntry, ModelState};
use vmux_ecs::session::{AgentId, Session};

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

impl AcpConfigProjection<'_, '_> {
    fn category<'a>(
        configs: &'a AcpSessionConfigState,
        category: &str,
    ) -> Option<&'a AcpSessionConfig> {
        configs
            .configs
            .iter()
            .find(|config| config.category.as_deref() == Some(category))
    }

    pub(super) fn display_value<'a>(
        &'a self,
        session: Entity,
        config: &'a AcpSessionConfig,
    ) -> &'a str {
        self.pending
            .iter()
            .find(|(p, entry)| p.parent() == session && entry.config_id == config.config_id)
            .map(|(_, entry)| entry.value.as_str())
            .unwrap_or(&config.current_value)
    }

    pub(super) fn display_name<'a>(
        &'a self,
        session: Entity,
        config: &'a AcpSessionConfig,
    ) -> &'a str {
        let value = self.display_value(session, config);
        config
            .values
            .iter()
            .find(|option| option.value == value)
            .map(|option| option.name.as_str())
            .unwrap_or(value)
    }

    pub(super) fn initial_value<'a>(
        &'a self,
        session: Entity,
        config: &'a AcpSessionConfig,
    ) -> &'a str {
        self.initial
            .iter()
            .find(|(p, entry)| p.parent() == session && entry.config_id == config.config_id)
            .map(|(_, entry)| entry.value.as_str())
            .unwrap_or(&config.current_value)
    }

    pub(super) fn get(&self, entity: Entity) -> Option<(ModelState, ModeState)> {
        let (agent_id, configs) = self.sessions.get(entity).ok()?;
        let mut model = ModelState {
            agent_key: agent_id.0.clone(),
            ..Default::default()
        };
        if let Some(configs) = configs {
            if let Some(cfg) = Self::category(configs, "model") {
                model.current_model_id = self.display_value(entity, cfg).to_string();
                model.current_model_name = self.display_name(entity, cfg).to_string();
                model.default_model_id = self.initial_value(entity, cfg).to_string();
                model.models = cfg
                    .values
                    .iter()
                    .map(|o| ModelOptionEntry {
                        id: o.value.clone(),
                        name: o.name.clone(),
                        description: o.description.clone().unwrap_or_default(),
                    })
                    .collect();
            }
            if let Some(cfg) = Self::category(configs, "thought_level") {
                model.effort_current = self.display_value(entity, cfg).to_string();
                model.effort_default = self.initial_value(entity, cfg).to_string();
                model.effort_levels = cfg.values.iter().map(|o| o.value.clone()).collect();
            }
        }
        let mode = match configs.and_then(|configs| Self::category(configs, "mode")) {
            Some(cfg) => ModeState {
                current_mode_id: self.display_value(entity, cfg).to_string(),
                modes: cfg
                    .values
                    .iter()
                    .map(|o| AcpModeOption {
                        id: o.value.clone(),
                        name: o.name.clone(),
                        description: o.description.clone(),
                    })
                    .collect(),
            },
            None => ModeState::default(),
        };
        Some((model, mode))
    }
}
