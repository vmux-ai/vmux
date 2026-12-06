use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use vmux_layout::space::FocusedSpace;
use vmux_setting::AppSettings;

#[derive(SystemParam)]
pub(in crate::host) struct AgentPageOpenWorkspace<'w, 's> {
    active_space: FocusedSpace<'w, 's>,
    hierarchy: vmux_layout::space::SpaceHierarchy<'w, 's>,
}

impl AgentPageOpenWorkspace<'_, '_> {
    pub(in crate::host) fn startup_dir(
        &self,
        entity: Entity,
        settings: &AppSettings,
    ) -> Option<vmux_setting::StartupDir> {
        let space_id = self
            .hierarchy
            .id(entity)
            .or_else(|| self.active_space.id().map(str::to_string))?;
        vmux_setting::StartupDir::resolve(settings, &space_id, None)
    }
}
