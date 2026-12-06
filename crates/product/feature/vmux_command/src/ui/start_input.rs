use crate::ui::composer::CommandComposerMenus;
use crate::ui::composer_controls::ComposerChips;
use dioxus::prelude::*;
use vmux_api::command_bar::{
    CommandPaletteDraftRequest, CommandPaletteProjection, CommandPaletteRemoveAttachmentRequest,
    CommandPaletteUiState, OpenId,
};
use vmux_api::prompt_media::{ChatPasteMedia, ChatPickFiles};
use vmux_ui::agent_accent::AgentAccent;
use vmux_ui::components::composer::PromptComposer;
use vmux_ui::components::composer_bar::ComposerBar;
use vmux_ui::hooks::send;
use vmux_ui::i18n::translate;

#[component]
pub(super) fn PaletteStartBox(
    open_id: OpenId,
    is_start: bool,
    q: String,
    ghost_text: String,
    projection: CommandPaletteProjection,
    palette_data: CommandPaletteUiState,
    workspace_selection_pending: bool,
    workspace_selection_error: String,
    on_keydown: EventHandler<KeyboardEvent>,
    on_send: EventHandler<()>,
) -> Element {
    let composer = projection.composer.clone();
    let accent = projection
        .accent_agent
        .as_deref()
        .map(AgentAccent::for_agent);
    let start_accent = accent.unwrap_or_else(|| AgentAccent::for_agent(""));
    let start_prompt_attachments = palette_data.composer_attachments.clone();
    let attachments = palette_data.attachments.clone();
    let start_submission_enabled = (!q.trim().is_empty() || !attachments.is_empty())
        && !workspace_selection_pending
        && workspace_selection_error.is_empty();
    let chips = ComposerChips::build(&composer, open_id);
    let opened_menu = if projection.menus.agent {
        Some(vmux_ui::components::composer_bar::ComposerMenuKind::Agent)
    } else if projection.menus.model {
        Some(vmux_ui::components::composer_bar::ComposerMenuKind::Model)
    } else if projection.menus.permission {
        Some(vmux_ui::components::composer_bar::ComposerMenuKind::Permission)
    } else if projection.menus.project {
        Some(vmux_ui::components::composer_bar::ComposerMenuKind::Project)
    } else if projection.menus.branch {
        Some(vmux_ui::components::composer_bar::ComposerMenuKind::Branch)
    } else {
        None
    };

    let start_composer_footer = rsx! {
        ComposerBar {
            opened: opened_menu,
            agent: Some(chips.agent),
            model: chips.model,
            permission: chips.permission,
            project: Some(chips.project),
            branch: chips.branch,
            is_git_repo: composer.is_git_repo,
            workspace_known: !composer.cwd.is_empty(),
            uncommitted: 0,
            ahead: 0,
        }
    };
    let start_menus = rsx! {
        CommandComposerMenus {
            composer: composer.clone(),
            palette: palette_data.clone(),
            open_id,
            menus: projection.menus,
            cursor: projection.menu_cursor as usize,
        }
    };

    rsx! {
        {start_menus}
        if !workspace_selection_error.is_empty() {
            div { role: "alert", class: "px-3 pb-2 text-xs text-destructive",
                "{workspace_selection_error}"
            }
        }
        PromptComposer {
            shared_transition: true,
            value: q.clone(),
            overlay: projection.row_text.clone().unwrap_or_default(),
            completion: ghost_text.clone(),
            attachments: start_prompt_attachments,
            placeholder: translate("command-composer-placeholder"),
            accent_color: format!("rgb({})", start_accent.rain_rgb),
            accent_gradient: start_accent.grad.to_string(),
            footer: Some(start_composer_footer),
            action_title: translate("command-send"),
            action_enabled: start_submission_enabled,
            on_input: move |query| {
                let _ = send(&CommandPaletteDraftRequest {
                    open_id,
                    query,
                    start: is_start,
                });
            },
            on_keydown: move |event| on_keydown.call(event),
            on_paste: move |_| {
                let _ = send(&ChatPasteMedia);
            },
            on_attach: move |_| {
                let _ = send(&ChatPickFiles);
            },
            on_remove_attachment: move |index: usize| {
                let Some(attachment) = attachments.get(index) else {
                    return;
                };
                let _ = send(&CommandPaletteRemoveAttachmentRequest {
                    open_id,
                    path: attachment.path.clone(),
                });
            },
            on_action: move |_| on_send.call(()),
        }
    }
}
