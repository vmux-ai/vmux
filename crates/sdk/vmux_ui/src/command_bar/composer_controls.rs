use crate::components::composer::{PROMPT_INPUT_ID, PromptFocus};
use crate::components::composer_bar::ComposerChip;
use crate::components::project_picker::ProjectPick;
use crate::hooks::send;
use crate::i18n::translate;
use dioxus::prelude::*;
use vmux_api::command_bar::{
    CommandPaletteAgent, CommandPaletteAgentMenuToggleRequest,
    CommandPaletteBranchMenuToggleRequest, CommandPaletteComposer,
    CommandPaletteMenuActivateRequest, CommandPaletteModelMenuToggleRequest,
    CommandPalettePermissionMenuToggleRequest, CommandPaletteProjectMenuToggleRequest, OpenId,
};
use vmux_api::protocol::AcpModeOption;
use vmux_api::session::ModelOptionEntry;
use vmux_api::space::{ProjectBranch, ProjectRow};

pub(super) struct ComposerChips {
    pub(super) agent: ComposerChip,
    pub(super) model: Option<ComposerChip>,
    pub(super) permission: Option<ComposerChip>,
    pub(super) project: ComposerChip,
    pub(super) branch: Option<ComposerChip>,
}

impl ComposerChips {
    pub(super) fn build(composer: &CommandPaletteComposer, open_id: OpenId) -> Self {
        if composer.loading {
            return Self {
                agent: ComposerChip::loading(),
                model: Some(ComposerChip::loading()),
                permission: None,
                project: ComposerChip::loading(),
                branch: None,
            };
        }

        let agent_icon = composer
            .agents
            .iter()
            .find(|agent| agent.url == composer.agent_url)
            .map(|agent| agent.icon.clone())
            .unwrap_or_default();
        let agent_seed = if composer.agent_url.is_empty() {
            composer.agent_title.clone()
        } else {
            composer.agent_url.clone()
        };
        let agent = ComposerChip::ready(
            composer.agent_title.clone(),
            translate("composer-choose-agent"),
        )
        .with_agent(agent_icon, agent_seed)
        .opens(EventHandler::new(move |()| {
            let _ = send(&CommandPaletteAgentMenuToggleRequest { open_id });
            PromptFocus::end(PROMPT_INPUT_ID);
        }));
        let model = match composer.model_name.is_empty() {
            true => None,
            false => Some(
                ComposerChip::ready(composer.model_name.clone(), translate("agent-change-model"))
                    .opens(EventHandler::new(move |()| {
                        let _ = send(&CommandPaletteModelMenuToggleRequest { open_id });
                        PromptFocus::end(PROMPT_INPUT_ID);
                    })),
            ),
        };
        let permission = if composer.permission_modes.is_empty() {
            None
        } else {
            Some(
                ComposerChip::ready(
                    composer.permission_name.clone(),
                    composer.permission_title.clone(),
                )
                .opens(EventHandler::new(move |()| {
                    let _ = send(&CommandPalettePermissionMenuToggleRequest { open_id });
                    PromptFocus::end(PROMPT_INPUT_ID);
                })),
            )
        };

        let project_seed = match ProjectRow::for_directory(&composer.projects, &composer.project) {
            Some(project) => project.identity_seed(),
            None => composer.project.as_str(),
        };
        let project = ComposerChip::ready(
            composer.workspace_label.clone(),
            composer.workspace_title.clone(),
        )
        .with_identity(project_seed)
        .opens(EventHandler::new(move |()| {
            let _ = send(&CommandPaletteProjectMenuToggleRequest { open_id });
        }));
        let branch = composer.is_git_repo.then(|| {
            ComposerChip::ready(composer.branch_label.clone(), composer.branch_title.clone())
                .with_identity(composer.branch_label.clone())
                .opens(EventHandler::new(move |()| {
                    let _ = send(&CommandPaletteBranchMenuToggleRequest { open_id });
                }))
        });

        Self {
            agent,
            model,
            permission,
            project,
            branch,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct MenuSelection(OpenId);

impl MenuSelection {
    pub(super) fn new(open_id: OpenId) -> Self {
        Self(open_id)
    }

    pub(super) fn activate(self, index: usize) {
        let _ = send(&CommandPaletteMenuActivateRequest {
            open_id: self.0,
            index: index as u32,
        });
        PromptFocus::end(PROMPT_INPUT_ID);
    }

    pub(super) fn agent(self, options: &[CommandPaletteAgent], url: &str) {
        let Some(index) = options.iter().position(|option| option.url == url) else {
            return;
        };
        self.activate(index);
    }

    pub(super) fn model(self, models: &[ModelOptionEntry], id: &str) {
        let Some(index) = models.iter().position(|model| model.id == id) else {
            return;
        };
        self.activate(index);
    }

    pub(super) fn permission(self, modes: &[AcpModeOption], id: &str) {
        let Some(index) = modes.iter().position(|mode| mode.id == id) else {
            return;
        };
        self.activate(index);
    }

    pub(super) fn project(self, projects: &[ProjectRow], pick: &ProjectPick) {
        let mut index = 0;
        for project in projects {
            if project.depth != 0 {
                continue;
            }
            if project.path == pick.project {
                self.activate(index);
                return;
            }
            index += 1;
        }
    }

    pub(super) fn branch(self, branches: &[ProjectBranch], pick: &ProjectPick) {
        let Some(index) = branches
            .iter()
            .position(|branch| branch.branch == pick.branch && branch.checkout == pick.checkout)
        else {
            return;
        };
        self.activate(index);
    }
}
