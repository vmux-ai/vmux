use crate::components::composer::{PROMPT_INPUT_ID, PromptFocus};
use crate::components::composer_bar::ComposerChip;
use crate::hooks::send;
use crate::i18n::translate;
use dioxus::prelude::*;
use vmux_api::command_bar::{
    CommandPaletteAgentMenuToggleRequest, CommandPaletteBranchMenuToggleRequest,
    CommandPaletteComposer, CommandPaletteModelMenuToggleRequest,
    CommandPalettePermissionMenuToggleRequest, CommandPaletteProjectMenuToggleRequest, OpenId,
};
use vmux_api::space::ProjectRow;

pub(super) struct ComposerChips {
    pub(super) agent: ComposerChip,
    pub(super) model: Option<ComposerChip>,
    pub(super) permission: Option<ComposerChip>,
    pub(super) project: ComposerChip,
    pub(super) branch: Option<ComposerChip>,
}

impl From<(&CommandPaletteComposer, OpenId)> for ComposerChips {
    fn from((composer, open_id): (&CommandPaletteComposer, OpenId)) -> Self {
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
