use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;

use super::super::acp::installed::{Checked, InstalledAgent};
use super::super::acp::registry::RegistryAgent;

#[derive(SystemParam)]
pub(in crate::host) struct AcpCatalog<'w, 's> {
    agents: Query<'w, 's, &'static RegistryAgent>,
    installed: Query<'w, 's, &'static RegistryAgent, With<InstalledAgent>>,
    checked: Query<'w, 's, (), With<Checked>>,
}

impl AcpCatalog<'_, '_> {
    pub(in crate::host) fn agent(&self, id: &str) -> Option<&RegistryAgent> {
        self.agents.iter().find(|agent| agent.id == id)
    }

    pub(super) fn installed_id(&self) -> Option<String> {
        self.installed.iter().next().map(|agent| agent.id.clone())
    }

    pub(super) fn pending(&self) -> bool {
        self.agents.iter().count() > self.checked.iter().count()
    }

    pub(in crate::host) fn icon(&self, id: &str) -> Option<String> {
        self.agent(id).and_then(|agent| agent.icon.clone())
    }

    pub(in crate::host) fn profile_name(
        &self,
        id: &str,
        config: Option<&vmux_setting::AcpAgentConfig>,
    ) -> String {
        self.agent(id)
            .map(|agent| agent.name.trim())
            .filter(|name| !name.is_empty())
            .or_else(|| {
                let name = config?.name.trim();
                (!name.is_empty()).then_some(name)
            })
            .unwrap_or(id)
            .to_string()
    }
}
