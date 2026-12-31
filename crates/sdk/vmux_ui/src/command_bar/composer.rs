use crate::components::composer::{PROMPT_INPUT_ID, PromptFocus};
use crate::components::model_menu::ModelMenu;
use crate::components::permission_menu::PermissionMenu;
use crate::components::project_picker::{GitRefPicker, ProjectPick, ProjectPicker};
use crate::components::prompt_box::PromptPopupPlacement;
use crate::components::provider_menu::ProviderMenu;
use crate::focus::FocusClaim;
use crate::hooks::send;
use dioxus::prelude::*;
use vmux_api::command_bar::{
    CommandPaletteComposer, CommandPaletteMenuActivateRequest, CommandPaletteMenuDismissRequest,
    CommandPaletteMenuHighlightRequest, CommandPaletteMenus, CommandPaletteUiState, OpenId,
};

#[component]
pub fn CommandComposerMenus(
    composer: CommandPaletteComposer,
    palette: CommandPaletteUiState,
    open_id: OpenId,
    menus: CommandPaletteMenus,
    cursor: usize,
) -> Element {
    let agents = composer.agents.clone();
    let models = composer.model_options.clone();
    let modes = composer.permission_modes.clone();
    let projects = composer.projects.clone();
    let branches = palette.branches.clone();
    let project_count = projects.iter().filter(|project| project.depth == 0).count();

    rsx! {
        if menus.agent {
            ProviderMenu {
                placement: PromptPopupPlacement::Downward,
                options: agents.clone(),
                selected_url: composer.agent_url.clone(),
                offline_only: composer.offline_only,
                cursor,
                on_hover: move |index| {
                    let _ = send(&CommandPaletteMenuHighlightRequest {
                        open_id,
                        index: index as u32,
                    });
                },
                on_select: move |url: String| {
                    if let Some(index) = agents.iter().position(|option| option.url == url) {
                        let _ = send(&CommandPaletteMenuActivateRequest {
                            open_id,
                            index: index as u32,
                        });
                        () = <()>::from(FocusClaim::from(PromptFocus(PROMPT_INPUT_ID.into())));
                    }
                },
                on_dismiss: move |()| {
                    let _ = send(&CommandPaletteMenuDismissRequest { open_id });
                },
            }
        }
        if menus.model {
            ModelMenu {
                placement: PromptPopupPlacement::Downward,
                models: models.clone(),
                current_model_id: composer.model_current_id.clone(),
                selected: cursor,
                on_hover: move |index| {
                    let _ = send(&CommandPaletteMenuHighlightRequest {
                        open_id,
                        index: index as u32,
                    });
                },
                on_select: move |(_index, model): (usize, vmux_api::session::ModelOptionEntry)| {
                    if let Some(index) = models.iter().position(|entry| entry.id == model.id) {
                        let _ = send(&CommandPaletteMenuActivateRequest {
                            open_id,
                            index: index as u32,
                        });
                        () = <()>::from(FocusClaim::from(PromptFocus(PROMPT_INPUT_ID.into())));
                    }
                },
                on_dismiss: move |()| {
                    let _ = send(&CommandPaletteMenuDismissRequest { open_id });
                },
            }
        }
        if menus.permission {
            PermissionMenu {
                placement: PromptPopupPlacement::Downward,
                modes: modes.clone(),
                current_mode_id: composer.permission_current_id.clone(),
                selected: cursor,
                on_hover: move |index| {
                    let _ = send(&CommandPaletteMenuHighlightRequest {
                        open_id,
                        index: index as u32,
                    });
                },
                on_select: move |mode: vmux_api::protocol::AcpModeOption| {
                    if let Some(index) = modes.iter().position(|entry| entry.id == mode.id) {
                        let _ = send(&CommandPaletteMenuActivateRequest {
                            open_id,
                            index: index as u32,
                        });
                        () = <()>::from(FocusClaim::from(PromptFocus(PROMPT_INPUT_ID.into())));
                    }
                },
                on_dismiss: move |()| {
                    let _ = send(&CommandPaletteMenuDismissRequest { open_id });
                },
            }
        }
        if menus.project {
            ProjectPicker {
                placement: PromptPopupPlacement::Downward,
                projects: projects.clone(),
                loaded: !composer.loading,
                cursor,
                on_hover: move |index| {
                    let _ = send(&CommandPaletteMenuHighlightRequest {
                        open_id,
                        index: index as u32,
                    });
                },
                on_pick: move |pick: ProjectPick| {
                    let mut index = 0;
                    for project in &projects {
                        if project.depth != 0 {
                            continue;
                        }
                        if project.path == pick.project {
                            let _ = send(&CommandPaletteMenuActivateRequest {
                                open_id,
                                index: index as u32,
                            });
                            () = <()>::from(FocusClaim::from(PromptFocus(PROMPT_INPUT_ID.into())));
                            return;
                        }
                        index += 1;
                    }
                },
                on_choose_another: move |()| {
                    let _ = send(&CommandPaletteMenuActivateRequest {
                        open_id,
                        index: project_count as u32,
                    });
                    () = <()>::from(FocusClaim::from(PromptFocus(PROMPT_INPUT_ID.into())));
                },
                on_dismiss: move |()| {
                    let _ = send(&CommandPaletteMenuDismissRequest { open_id });
                },
            }
        }
        if menus.branch {
            GitRefPicker {
                placement: PromptPopupPlacement::Downward,
                project: composer.project.clone(),
                branches: branches.clone(),
                loaded: palette.branch_project == composer.project,
                cursor,
                on_hover: move |index| {
                    let _ = send(&CommandPaletteMenuHighlightRequest {
                        open_id,
                        index: index as u32,
                    });
                },
                on_pick: move |pick: ProjectPick| {
                    if let Some(index) = branches.iter().position(|branch| {
                        branch.branch == pick.branch && branch.checkout == pick.checkout
                    }) {
                        let _ = send(&CommandPaletteMenuActivateRequest {
                            open_id,
                            index: index as u32,
                        });
                        () = <()>::from(FocusClaim::from(PromptFocus(PROMPT_INPUT_ID.into())));
                    }
                },
                on_dismiss: move |()| {
                    let _ = send(&CommandPaletteMenuDismissRequest { open_id });
                },
            }
        }
    }
}
