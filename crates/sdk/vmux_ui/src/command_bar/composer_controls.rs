use crate::components::composer::{PROMPT_INPUT_ID, PromptFocus};
use crate::components::composer_bar::{ComposerChip, ComposerChipVisual};
use crate::focus::FocusClaim;
use crate::hooks::send;
use crate::i18n::translate;
use dioxus::prelude::*;
use vmux_api::ProjectDirectoryMatch;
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
            let loading = ComposerChip {
                loading: true,
                ..ComposerChip::default()
            };
            return Self {
                agent: loading.clone(),
                model: Some(loading.clone()),
                permission: None,
                project: loading,
                branch: None,
            };
        }
        let identity_visual = |seed: &str| match seed.is_empty() {
            true => ComposerChipVisual::Kind,
            false => ComposerChipVisual::Identity {
                seed: seed.to_string(),
            },
        };
        let agent_icon = composer
            .agents
            .iter()
            .find(|agent| agent.url == composer.agent_url)
            .map(|agent| agent.icon.clone())
            .unwrap_or_default();
        let agent_seed = match composer.agent_url.is_empty() {
            true => composer.agent_title.clone(),
            false => composer.agent_url.clone(),
        };
        let agent = ComposerChip {
            label: composer.agent_title.clone(),
            title: translate("composer-choose-agent"),
            visual: ComposerChipVisual::Agent {
                icon: agent_icon,
                seed: agent_seed,
            },
            on_open: Some(EventHandler::new(move |()| {
                let _ = send(&CommandPaletteAgentMenuToggleRequest { open_id });
                () = <()>::from(FocusClaim::from(PromptFocus(PROMPT_INPUT_ID.into())));
            })),
            ..ComposerChip::default()
        };
        let model = (!composer.model_name.is_empty()).then(|| ComposerChip {
            label: composer.model_name.clone(),
            title: translate("agent-change-model"),
            on_open: Some(EventHandler::new(move |()| {
                let _ = send(&CommandPaletteModelMenuToggleRequest { open_id });
                () = <()>::from(FocusClaim::from(PromptFocus(PROMPT_INPUT_ID.into())));
            })),
            ..ComposerChip::default()
        });
        let permission = (!composer.permission_modes.is_empty()).then(|| ComposerChip {
            label: composer.permission_name.clone(),
            title: composer.permission_title.clone(),
            on_open: Some(EventHandler::new(move |()| {
                let _ = send(&CommandPalettePermissionMenuToggleRequest { open_id });
                () = <()>::from(FocusClaim::from(PromptFocus(PROMPT_INPUT_ID.into())));
            })),
            ..ComposerChip::default()
        });
        let project_seed = Option::<&ProjectRow>::from(ProjectDirectoryMatch(
            &composer.projects,
            &composer.project,
        ))
        .map_or(composer.project.as_str(), AsRef::as_ref);
        let project = ComposerChip {
            label: composer.workspace_label.clone(),
            title: composer.workspace_title.clone(),
            visual: identity_visual(project_seed),
            on_open: Some(EventHandler::new(move |()| {
                let _ = send(&CommandPaletteProjectMenuToggleRequest { open_id });
            })),
            ..ComposerChip::default()
        };
        let branch = composer.is_git_repo.then(|| ComposerChip {
            label: composer.branch_label.clone(),
            title: composer.branch_title.clone(),
            visual: identity_visual(&composer.branch_label),
            on_open: Some(EventHandler::new(move |()| {
                let _ = send(&CommandPaletteBranchMenuToggleRequest { open_id });
            })),
            ..ComposerChip::default()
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
