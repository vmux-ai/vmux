use std::path::Path;

use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_api::protocol::AgentAttachment;
use vmux_ecs::{PendingPrompt, PendingPromptAttachments};
use vmux_layout::space::FocusedSpace;
use vmux_layout::tab::TabWorkspace;
use vmux_session::AgentConversationTitle;
use vmux_setting::AppSettings;

use super::PageOpener;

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

impl PageOpener<'_, '_> {
    pub(in crate::host) fn bind_workspace(&mut self, stack: Entity, cwd: &Path) {
        let Some((tab_entity, _)) = self.tab(stack) else {
            return;
        };
        let cwd = cwd.to_string_lossy().into_owned();
        if let Ok(mut tab) = self.tabs.get_mut(tab_entity) {
            tab.startup_dir = Some(cwd.clone());
        }
        if let Ok(mut workspace) = self.workspaces.get_mut(tab_entity) {
            workspace.project_dir.clone_from(&cwd);
        } else {
            self.commands
                .entity(tab_entity)
                .insert(TabWorkspace { project_dir: cwd });
        }
    }

    pub(super) fn enqueue_initial_prompt(
        &mut self,
        session: Entity,
        stack: Entity,
        initial_prompt: Option<String>,
        initial_attachments: Vec<AgentAttachment>,
    ) {
        let prompt = initial_prompt.unwrap_or_default();
        if prompt.trim().is_empty() && initial_attachments.is_empty() {
            return;
        }
        if let Some(title) = AgentConversationTitle::from_prompt(&prompt) {
            self.commands
                .entity(session)
                .insert((title, vmux_session::TitlePending));
        }
        self.queues
            .enqueue(session, prompt, initial_attachments, false);
        self.commands
            .entity(stack)
            .remove::<(PendingPrompt, PendingPromptAttachments)>();
    }
}
