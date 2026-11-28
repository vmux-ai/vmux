use crate::ui::composer::CommandComposerMenus;
use crate::ui::composer_driver::ComposerChips;
use crate::ui::input_driver::{CommandBarField, PaletteInput, Readline, TypedDigit};
use dioxus::prelude::*;
use vmux_api::command_bar::{
    CommandBarControl, CommandBarUiState, CommandPaletteActivateRequest,
    CommandPaletteDraftRequest, CommandPaletteHighlightRequest, CommandPaletteHistoryMoveRequest,
    CommandPaletteMediaActivateRequest, CommandPaletteMediaDismissRequest,
    CommandPaletteMediaHighlightRequest, CommandPaletteMediaMoveRequest,
    CommandPaletteMenuActivateRequest, CommandPaletteMenuDismissRequest,
    CommandPaletteMenuMoveRequest, CommandPaletteRemoveAttachmentRequest,
    CommandPaletteSubmitRequest, CommandPaletteUiState, InvokeRequest, PaletteGlyph, PaletteMode,
};
use vmux_api::input::KeyContextRequest;
use vmux_api::prompt_media::{ChatPasteMedia, ChatPickFiles};
use vmux_ui::agent_accent::AgentAccent;
use vmux_ui::components::composer::{PROMPT_INPUT_ID, PromptComposer, PromptFocus};
use vmux_ui::components::composer_bar::ComposerBar;
use vmux_ui::components::icon::Icon;
use vmux_ui::components::prompt_box::{PromptBox, PromptPopup, PromptPopupPlacement};
use vmux_ui::components::prompt_media_options::PromptMediaOptions;
use vmux_ui::dom::DomSelection;
use vmux_ui::hooks::Unclaimed;
use vmux_ui::hooks::{send, use_key_claim, use_ui_state};
use vmux_ui::i18n::translate;
use vmux_ui::icon::BuiltinIconView;
use vmux_ui::ime::use_ime_guard;
use vmux_ui::prompt_recall::PromptHistoryDirection;
use vmux_ui::scroll::ScrollIntoView;

use crate::CommandPaletteSurface;

pub use panel::CommandBarPanel;
pub use row::ResultRow;

mod composer;
mod composer_driver;
mod input_driver;
mod panel;
mod readline_driver;
mod row;

pub fn use_command_bar_ui() -> Signal<CommandBarUiState> {
    let ui = use_ui_state::<CommandBarUiState>();
    let state = ui.state;
    let mut handled_focus_revision = use_signal(|| 0);
    use_effect(move || {
        let effect = state().focus;
        if effect.revision <= *handled_focus_revision.peek() {
            return;
        }
        handled_focus_revision.set(effect.revision);
        if effect.revision != 0 {
            PromptFocus::end(PROMPT_INPUT_ID);
        }
    });
    state
}

#[component]
pub fn CommandPalette(props: PaletteProps) -> Element {
    let surface = props.surface;
    let is_start = surface.is_start();
    let on_close = props.on_close;
    let on_activity = props.on_activity;

    let mut input = PaletteInput::use_hook();
    let tree = props.state;
    let state = use_memo(move || tree().snapshot);
    let host_state = use_memo(move || tree().palette);
    let ime = use_ime_guard();
    let mut handled_close = use_signal(|| None);

    use_drop(move || {
        let _ = send(&KeyContextRequest { keys: Vec::new() });
    });

    use_effect(move || {
        let opened = state();
        if !is_start && input.refocus(opened.open_id) {
            CommandBarField::focus(&opened);
        }
    });

    use_effect(move || {
        let snapshot = host_state.read();
        let _ = snapshot.projection.query.as_str();
        let _ = snapshot.projection.selected;
        on_activity.call(());
    });

    let mut handled_attachment = use_signal(|| None);
    use_effect(move || {
        let opened = state();
        let revision = {
            let snapshot = host_state.read();
            if snapshot.open_id != opened.open_id || snapshot.attachment_sequence == 0 {
                return;
            }
            (snapshot.open_id, snapshot.attachment_sequence)
        };
        if Some(revision) == *handled_attachment.peek() {
            return;
        }
        handled_attachment.set(Some(revision));
        PromptFocus::end(PROMPT_INPUT_ID);
    });

    let input_id = if is_start {
        PROMPT_INPUT_ID
    } else {
        CommandBarField::INPUT_ID
    };
    use_effect(move || {
        let opened = state();
        let snapshot = host_state.read();
        if snapshot.open_id != opened.open_id {
            return;
        }
        let projection = &snapshot.projection;
        input.apply_host_input(opened.open_id, projection.input_revision, input_id);
    });
    use_effect(move || {
        let opened = state();
        let snapshot = host_state.read();
        if snapshot.open_id != opened.open_id || snapshot.projection.close_revision == 0 {
            return;
        }
        let close = (snapshot.open_id, snapshot.projection.close_revision);
        if Some(close) == *handled_close.peek() {
            return;
        }
        handled_close.set(Some(close));
        on_close.call(());
    });
    let keys = use_key_claim(Unclaimed::Types, move || {
        let mut context = vec!["command-bar".to_string()];
        let snapshot = host_state.read();
        if snapshot.open_id == state().open_id && snapshot.projection.menus.is_open() {
            context.push("command-bar.menu".to_string());
        } else {
            if is_start && snapshot.open_id == state().open_id && snapshot.media_query.is_some() {
                context.push("command-bar.media".to_string());
            }
        }
        context
    });

    let state_val = state();
    let host_snapshot = host_state();
    let palette_data = if host_snapshot.open_id == state_val.open_id {
        host_snapshot
    } else {
        CommandPaletteUiState::default()
    };
    let projection = std::rc::Rc::new(palette_data.projection.clone());
    let attachments = std::rc::Rc::new(palette_data.attachments.clone());
    let canonical_q = projection.query.clone();
    let url_presentation = vmux_path::UrlPresentation::new(&canonical_q);
    let q = if is_start {
        canonical_q.clone()
    } else {
        url_presentation.text().to_string()
    };
    let file_only = q.trim_start().starts_with('@');
    let ghost_text = if is_start {
        projection.ghost.clone()
    } else {
        url_presentation.ghost(&projection.ghost)
    };
    let media_menu_open = is_start && palette_data.media_query.is_some();
    let media_sel = (palette_data.media_selected as usize)
        .min(palette_data.media_options.len().saturating_sub(1));
    let media_loading = palette_data.media_loading;
    let media_options = palette_data.media_options.clone();

    use_effect(move || {
        let snapshot = host_state.read();
        if snapshot.open_id != state().open_id {
            return;
        }
        ScrollIntoView::nearest(&format!(
            "command-bar-item-{}",
            snapshot.projection.selected
        ));
    });

    use_effect(move || {
        let snapshot = host_state.read();
        if snapshot.open_id != state().open_id {
            return;
        }
        ScrollIntoView::nearest(&format!("prompt-media-item-{}", snapshot.media_selected));
    });

    let composer = projection.composer.clone();
    let accent = projection
        .accent_agent
        .as_deref()
        .map(AgentAccent::for_agent);
    let start_accent = accent.unwrap_or_else(|| AgentAccent::for_agent(""));
    let start_prompt_attachments = palette_data.composer_attachments.clone();
    let workspace_selection = tree().workspace_selection;
    let start_submission_enabled = (!q.trim().is_empty() || !attachments.is_empty())
        && !workspace_selection.pending
        && workspace_selection.error.is_empty();
    let chips = ComposerChips::build(&composer, state_val.open_id);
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
            open_id: state_val.open_id,
            menus: projection.menus,
            cursor: projection.menu_cursor as usize,
        }
    };

    let start_keydown = {
        let projection = projection.clone();
        let query = q.clone();
        move |e: KeyboardEvent| {
            if let Some(edited) =
                Readline::chord(&e, keys, &query, &projection.ghost, PROMPT_INPUT_ID)
            {
                let _ = send(&CommandPaletteDraftRequest {
                    open_id: state().open_id,
                    query: edited,
                    start: is_start,
                });
                return;
            }
            if e.key() == Key::Tab {
                keys.on_keydown(&e, |_| false);
                return;
            }

            let ctrl = e.modifiers().contains(Modifiers::CONTROL);
            if !ctrl
                && projection.numbered
                && query.trim().is_empty()
                && let Some(digit) = TypedDigit::from_event(&e)
                && digit < projection.numbered_count as usize
            {
                e.prevent_default();
                let _ = send(&CommandPaletteHighlightRequest {
                    open_id: state().open_id,
                    index: digit as u32,
                });
                return;
            }
            let direction = if e.modifiers().meta() || e.modifiers().alt() || e.modifiers().shift()
            {
                None
            } else {
                match (e.code(), ctrl) {
                    (Code::ArrowDown, false) | (Code::KeyN | Code::KeyJ, true) => Some(true),
                    (Code::ArrowUp, false) | (Code::KeyP | Code::KeyK, true) => Some(false),
                    _ => None,
                }
            };
            let go_down = direction == Some(true);
            let go_up = direction == Some(false);

            if projection.menus.is_open() {
                let handled = direction.is_some()
                    || e.key() == Key::Enter && !e.modifiers().shift()
                    || e.key() == Key::Escape
                    || ctrl && e.code() == Code::KeyC;
                if !handled {
                    return;
                }
                e.prevent_default();
                if keys.resolves() {
                    keys.on_keydown(&e, |_| false);
                    return;
                }
                if e.key() == Key::Escape || (ctrl && e.code() == Code::KeyC) {
                    let _ = send(&CommandPaletteMenuDismissRequest {
                        open_id: state().open_id,
                    });
                    return;
                }
                if let Some(next) = direction {
                    let _ = send(&CommandPaletteMenuMoveRequest {
                        open_id: state().open_id,
                        next,
                    });
                    return;
                }
                if e.key() == Key::Enter && !e.modifiers().shift() {
                    let _ = send(&CommandPaletteMenuActivateRequest {
                        open_id: state().open_id,
                        index: projection.menu_cursor,
                    });
                    return;
                }
            }

            if media_menu_open {
                let handled = go_down
                    || go_up
                    || e.key() == Key::Enter && !e.modifiers().shift()
                    || e.key() == Key::Escape
                    || ctrl && e.code() == Code::KeyC;
                if keys.resolves() && handled {
                    keys.on_keydown(&e, |_| false);
                    return;
                }
                if go_down || go_up {
                    e.prevent_default();
                    let _ = send(&CommandPaletteMediaMoveRequest {
                        open_id: state().open_id,
                        next: go_down,
                    });
                    return;
                }
                if e.key() == Key::Enter && !e.modifiers().shift() {
                    e.prevent_default();
                    let _ = send(&CommandPaletteMediaActivateRequest {
                        open_id: state().open_id,
                        index: None,
                    });
                    return;
                }
                if e.key() == Key::Escape || ctrl && e.code() == Code::KeyC {
                    e.prevent_default();
                    let _ = send(&CommandPaletteMediaDismissRequest {
                        open_id: state().open_id,
                    });
                    return;
                }
            }

            let wanted = match projection.history_recalling {
                true => PromptHistoryDirection::from_menu(direction),
                false => {
                    let (start, end) = DomSelection::in_field(PROMPT_INPUT_ID);
                    let entering = go_up && projection.selected == 0;
                    entering
                        .then(|| {
                            PromptHistoryDirection::from_key(
                                &e.key().to_string(),
                                ctrl,
                                &query,
                                start,
                                end,
                            )
                        })
                        .flatten()
                }
            };
            if let Some(wanted) = wanted {
                e.prevent_default();
                let _ = send(&CommandPaletteHistoryMoveRequest {
                    open_id: state().open_id,
                    older: matches!(wanted, PromptHistoryDirection::Older),
                });
                return;
            }

            if go_down {
                keys.on_keydown(&e, |_| false);
            } else if go_up {
                keys.on_keydown(&e, |_| false);
            } else if e.key() == Key::Escape || (ctrl && e.code() == Code::KeyC) {
                keys.on_keydown(&e, |_| false);
            } else if e.key() == Key::Enter && !e.modifiers().shift() {
                e.prevent_default();
                if keys.resolves() {
                    keys.on_keydown(&e, |_| false);
                } else {
                    let _ = send(&CommandPaletteSubmitRequest {
                        open_id: state().open_id,
                    });
                }
            }
        }
    };
    let modal_keydown = {
        let projection = projection.clone();
        let query = q.clone();
        let canonical = canonical_q.clone();
        let ghost = ghost_text.clone();
        move |e: KeyboardEvent| {
            if ime.swallows(&e) {
                return;
            }
            if let Some(edited) =
                Readline::chord(&e, keys, &query, &ghost, CommandBarField::INPUT_ID)
            {
                let _ = send(&CommandPaletteDraftRequest {
                    open_id: state().open_id,
                    query: vmux_path::UrlPresentation::new(&canonical).edit(&edited),
                    start: is_start,
                });
                return;
            }
            if e.key() == Key::Escape && !projection.menus.is_open() {
                e.prevent_default();
                on_close.call(());
                return;
            }
            let ctrl = e.modifiers().contains(Modifiers::CONTROL);
            if !ctrl
                && projection.numbered
                && query.trim().is_empty()
                && let Some(digit) = TypedDigit::from_event(&e)
                && digit < projection.numbered_count as usize
            {
                e.prevent_default();
                let _ = send(&CommandPaletteHighlightRequest {
                    open_id: state().open_id,
                    index: digit as u32,
                });
                return;
            }
            if e.key() == Key::Enter {
                e.prevent_default();
                if keys.resolves() {
                    keys.on_keydown(&e, |_| false);
                } else {
                    let _ = send(&CommandPaletteSubmitRequest {
                        open_id: state().open_id,
                    });
                }
                return;
            }
            keys.on_keydown(&e, |_| false);
        }
    };
    let on_send = move |_| {
        let _ = send(&CommandPaletteSubmitRequest {
            open_id: state().open_id,
        });
    };
    let removable_attachments = attachments.clone();

    rsx! {
        div { class: "relative",
            if is_start {
                {start_menus}
                if !workspace_selection.error.is_empty() {
                    div { role: "alert", class: "px-3 pb-2 text-xs text-destructive",
                        "{workspace_selection.error}"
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
                            open_id: state().open_id,
                            query,
                            start: is_start,
                        });
                    },
                    on_keydown: start_keydown,
                    on_paste: move |_| {
                        let _ = send(&ChatPasteMedia);
                    },
                    on_attach: move |_| {
                        let _ = send(&ChatPickFiles);
                    },
                    on_remove_attachment: move |index: usize| {
                        let Some(attachment) = removable_attachments.get(index) else {
                            return;
                        };
                        let _ = send(&CommandPaletteRemoveAttachmentRequest {
                            open_id: state().open_id,
                            path: attachment.path.clone(),
                        });
                    },
                    on_action: on_send,
                }
            } else {
                PromptBox {
                    glass: false,
                    class: "px-1.5 py-2",
                    div { class: "flex w-full min-w-0 flex-1 items-center gap-2 overflow-hidden rounded-lg bg-foreground/5 px-2",
                        if !file_only {
                            PaletteModeChip {
                                mode: projection.mode.clone(),
                                label: projection.mode_label.clone(),
                            }
                        }
                        if let Some(glyph) = projection.glyph {
                            PaletteGlyphIcon { glyph }
                        }
                        div { class: "relative min-w-0 flex-1 overflow-hidden",
                            if let Some(row_text) = projection.row_text.clone() {
                                div { class: "pointer-events-none absolute inset-0 flex items-center",
                                    span { class: "truncate text-base text-foreground", "{row_text}" }
                                }
                            } else if !ghost_text.is_empty() {
                                div { class: "pointer-events-none absolute inset-0 flex items-center",
                                    span { class: "invisible text-base", "{q}" }
                                    span { class: "text-base text-muted-foreground/40", "{ghost_text}" }
                                }
                            }
                            input {
                                id: "command-bar-input",
                                r#type: "text",
                                "data-ghost": "{ghost_text}",
                                class: if projection.row_text.is_some() {
                                    "w-full min-w-0 cursor-text bg-transparent py-2.5 text-base text-transparent caret-foreground outline-none placeholder:text-muted-foreground"
                                } else {
                                    "w-full min-w-0 cursor-text bg-transparent py-2.5 text-base text-foreground caret-foreground outline-none placeholder:text-muted-foreground"
                                },
                                placeholder: if projection.row_text.is_some() { String::new() } else { projection.placeholder.clone() },
                                value: "{q}",
                                autofocus: true,
                                oncopy: {
                                    let canonical = canonical_q.clone();
                                    let displayed = q.clone();
                                    move |event| {
                                        let (start, end) =
                                            DomSelection::in_field(CommandBarField::INPUT_ID);
                                        if start == 0 && end == displayed.len() && canonical != displayed {
                                            event.prevent_default();
                                            vmux_ui::clipboard::Clipboard::write(&canonical);
                                        }
                                    }
                                },
                                oninput: move |event| {
                                    let _ = send(&CommandPaletteDraftRequest {
                                        open_id: state().open_id,
                                        query: vmux_path::UrlPresentation::new(&canonical_q).edit(&event.value()),
                                        start: is_start,
                                    });
                                },
                                oncompositionstart: move |_| ime.start(),
                                oncompositionend: move |_| ime.commit(),
                                onkeydown: modal_keydown,
                            }
                        }
                        for control in state_val.controls.iter().cloned() {
                            CommandBarControlButton { control }
                        }
                    }
                }
            }
            if !projection.menus.is_open() && media_menu_open {
                PromptPopup {
                    placement: PromptPopupPlacement::Downward,
                    id: "command-bar-results",
                    PromptMediaOptions {
                        items: media_options,
                        selected: media_sel,
                        loading: media_loading,
                        loading_label: translate("agent-loading-media"),
                        empty_label: translate("agent-no-matching-media"),
                        on_hover: move |index| {
                            let _ = send(&CommandPaletteMediaHighlightRequest {
                                open_id: state().open_id,
                                index: index as u32,
                            });
                        },
                        on_select: move |index| {
                            let _ = send(&CommandPaletteMediaActivateRequest {
                                open_id: state().open_id,
                                index: Some(index as u32),
                            });
                        },
                    }
                }
            }
            if !projection.menus.is_open() && !media_menu_open && !projection.rows.is_empty() {
                PromptPopup {
                    placement: if is_start { PromptPopupPlacement::Downward } else { PromptPopupPlacement::Inline },
                    id: "command-bar-results",
                    class: if is_start { "" } else { "max-h-80 overflow-x-hidden overflow-y-auto border-t border-border" },
                for (i, item) in projection.rows.iter().enumerate() {
                    ResultRow {
                        key: "{i}",
                        index: i,
                        item: item.clone(),
                        selected: i == projection.selected as usize
                            && (projection.navigating || !q.trim().is_empty()),
                        on_activate: move |_| {
                            let _ = send(&CommandPaletteActivateRequest {
                                open_id: state().open_id,
                                index: i as u32,
                            });
                        },
                        on_hover: move |_| {
                            if is_start {
                                let _ = send(&CommandPaletteHighlightRequest {
                                    open_id: state().open_id,
                                    index: i as u32,
                                });
                            }
                        },
                    }
                }
                }
            }
        }
    }
}

#[component]
fn PaletteModeChip(mode: PaletteMode, label: String) -> Element {
    if matches!(&mode, PaletteMode::Picking(_)) {
        if label.is_empty() {
            return rsx! {};
        }
        return rsx! {
            span { class: "shrink-0 rounded-md bg-glass-hover px-2 py-1 text-ui-xs font-medium text-muted-foreground", "{label}" }
        };
    }
    let id = match mode {
        PaletteMode::Ex => "palette-mode-ex",
        PaletteMode::Command => "palette-mode-command",
        PaletteMode::Path => "palette-mode-path",
        PaletteMode::Slash => "palette-mode-slash",
        PaletteMode::Picking(_) => "",
        PaletteMode::Search | PaletteMode::Url => "",
    };
    let label = if id.is_empty() {
        String::new()
    } else {
        translate(id)
    };
    rsx! {
        if !label.is_empty() {
            span {
                class: "shrink-0 rounded-md bg-accent/15 px-2 py-1 text-ui-xs font-medium text-accent-foreground",
                "{label}"
            }
        }
    }
}

#[component]
fn PaletteGlyphIcon(glyph: PaletteGlyph) -> Element {
    let class = "h-4 w-4 shrink-0 text-muted-foreground";
    match glyph {
        PaletteGlyph::Command => rsx! {
            span { class: "select-none font-mono text-base text-muted-foreground", ">_" }
        },
        PaletteGlyph::Path => rsx! {
            Icon { class,
                path { d: "M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z" }
                path { d: "M14 2v4a2 2 0 0 0 2 2h4" }
            }
        },
        PaletteGlyph::Url => rsx! {
            Icon { class,
                path { d: "M12 2a10 10 0 1 0 0 20 10 10 0 0 0 0-20Z" }
                path { d: "M2 12h20" }
                path { d: "M12 2a15.3 15.3 0 0 1 4 10 15.3 15.3 0 0 1-4 10 15.3 15.3 0 0 1-4-10 15.3 15.3 0 0 1 4-10Z" }
            }
        },
        PaletteGlyph::Search => rsx! {
            Icon { class,
                circle { cx: "11", cy: "11", r: "8" }
                path { d: "m21 21-4.3-4.3" }
            }
        },
    }
}

#[component]
fn CommandBarControlButton(control: CommandBarControl) -> Element {
    let id = control.id.clone();
    rsx! {
        button {
            r#type: "button",
            aria_label: control.label,
            title: control.title,
            class: "flex h-7 w-7 shrink-0 items-center justify-center rounded-md text-muted-foreground hover:bg-foreground/10 hover:text-foreground",
            onmousedown: move |event| {
                event.prevent_default();
                event.stop_propagation();
            },
            onclick: move |event| {
                event.prevent_default();
                event.stop_propagation();
                let _ = send(&InvokeRequest {
                    id: id.clone(),
                    open: None,
                });
            },
            BuiltinIconView { icon: control.icon, class: "h-4 w-4".to_string() }
        }
    }
}

#[derive(Props, Clone, PartialEq)]
pub struct PaletteProps {
    pub state: ReadSignal<CommandBarUiState>,
    pub surface: CommandPaletteSurface,
    pub on_close: EventHandler<()>,
    pub on_activity: EventHandler<()>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, rc::Rc};
    use vmux_api::command_bar::{CommandBarFocusEffect, CommandBarOpenEvent};
    use vmux_api::{BinEvent, UiStateFrame};
    use vmux_ui::transport::{
        BytesListener, HostBinding, HostScope, PageHost, event_listener::EventListenerError,
    };

    #[component]
    fn StartFocusFixture() -> Element {
        let state = use_command_bar_ui();
        rsx! { CommandPalette {
            state,
            surface: CommandPaletteSurface::Start,
            on_close: move |_| {},
            on_activity: move |_| {},
        } }
    }

    #[derive(Default)]
    struct FocusHost {
        listeners: RefCell<Vec<BytesListener>>,
        focused: RefCell<Vec<String>>,
    }

    impl PageHost for FocusHost {
        fn send(&self, _: &str, _: &[u8]) -> Result<(), EventListenerError> {
            Ok(())
        }

        fn listen(&self, id: &str, listener: BytesListener) -> Result<(), EventListenerError> {
            if id == CommandBarUiState::id() {
                self.listeners.borrow_mut().push(listener);
            }
            Ok(())
        }

        fn focus_element(&self, element_id: &str) {
            self.focused.borrow_mut().push(element_id.to_string());
        }
    }

    impl FocusHost {
        fn receive(&self, bytes: &[u8]) {
            for listener in &mut *self.listeners.borrow_mut() {
                listener(bytes);
            }
        }

        fn publish(&self, open_id: u64, focus: u64) {
            let frame = UiStateFrame::<
                CommandBarUiState,
                vmux_api::command_bar::CommandBarUiStatePatch,
            >::Snapshot(CommandBarUiState {
                snapshot: CommandBarOpenEvent {
                    open_id: vmux_api::command_bar::OpenId(open_id),
                    ..Default::default()
                },
                palette: CommandPaletteUiState {
                    open_id: vmux_api::command_bar::OpenId(open_id),
                    ..Default::default()
                },
                focus: CommandBarFocusEffect { revision: focus },
                ..Default::default()
            });
            let bytes = rkyv::to_bytes::<rkyv::rancor::Error>(&frame).unwrap();
            self.receive(&bytes);
        }
    }

    struct FocusPage {
        host: Rc<FocusHost>,
        dom: VirtualDom,
    }

    impl FocusPage {
        fn new() -> Self {
            let host = Rc::new(FocusHost::default());
            let _scope = HostScope::enter(host.clone());
            let mut dom = VirtualDom::new(StartFocusFixture);
            dom.provide_root_context(HostBinding(host.clone()));
            dom.rebuild_in_place();
            dom.render_immediate_to_vec();
            dom.render_immediate_to_vec();
            Self { host, dom }
        }

        fn publish(&mut self, open_id: u64, focus: u64) {
            let _scope = HostScope::enter(self.host.clone());
            self.host.publish(open_id, focus);
            self.dom.render_immediate_to_vec();
            self.dom.render_immediate_to_vec();
        }

        #[cfg(host)]
        #[cfg(all(host, feature = "host"))]
        fn receive(&mut self, bytes: &[u8]) {
            let _scope = HostScope::enter(self.host.clone());
            self.host.receive(bytes);
            self.dom.render_immediate_to_vec();
            self.dom.render_immediate_to_vec();
        }
    }

    #[test]
    fn prewarmed_start_does_not_focus_without_a_host_focus_request() {
        let mut selected = FocusPage::new();
        let mut spare = FocusPage::new();
        selected.publish(1, 0);
        spare.publish(2, 0);
        assert!(
            spare.host.focused.borrow().is_empty(),
            "prewarming cannot claim the composer caret"
        );
        assert!(selected.host.focused.borrow().is_empty());
        selected.publish(1, 1);
        assert_eq!(*selected.host.focused.borrow(), [PROMPT_INPUT_ID]);
        spare.publish(3, 0);
        assert!(
            spare.host.focused.borrow().is_empty(),
            "a new spare cannot take focus from the selected Start"
        );
    }

    #[cfg(all(host, feature = "host"))]
    mod replay {
        use super::*;
        use bevy::prelude::*;
        use bevy_cef::prelude::{
            BinHostEmitEvent, BinIpcEpoch, BinIpcNavigationRevision, BinIpcSurfaceGeneration,
            Browsers, UiInput,
        };
        use vmux_ecs::{UiStatePlugin, UiStateWrite};

        #[derive(Resource, Default)]
        struct Emitted(Vec<(Entity, Vec<u8>)>);

        impl Emitted {
            fn record(event: On<BinHostEmitEvent>, mut emitted: ResMut<Self>) {
                if event.id() == CommandBarUiState::id() {
                    event.mark_delivered();
                    emitted.0.push((event.webview(), event.payload().to_vec()));
                }
            }

            fn take(&mut self, view: Entity) -> Vec<u8> {
                let position = self
                    .0
                    .iter()
                    .rposition(|(target, _)| *target == view)
                    .unwrap();
                self.0.remove(position).1
            }
        }

        struct Cache {
            app: App,
        }

        impl Cache {
            fn new() -> Self {
                let mut app = App::new();
                app.add_plugins((
                    MinimalPlugins,
                    UiStatePlugin::<CommandBarUiState>::default(),
                ))
                .insert_non_send(Browsers::default())
                .init_resource::<Emitted>()
                .add_observer(Emitted::record);
                app.world_mut().spawn(vmux_api::UiEventPermissions {
                    url: "vmux://start/",
                    owns_subtree: false,
                    permissions: &[CommandBarUiState::PERMISSION],
                });
                Self { app }
            }

            fn page(&mut self) -> Entity {
                let view = self
                    .app
                    .world_mut()
                    .spawn((
                        vmux_ecs::PageMetadata {
                            url: "vmux://start/".into(),
                            ..Default::default()
                        },
                        BinIpcSurfaceGeneration(1),
                        BinIpcNavigationRevision(1),
                        BinIpcEpoch(1),
                    ))
                    .id();
                self.app
                    .world_mut()
                    .non_send_mut::<Browsers>()
                    .set_externally_hosted(view);
                view
            }

            fn take(&mut self, view: Entity) -> Vec<u8> {
                self.app.world_mut().resource_mut::<Emitted>().take(view)
            }
        }

        #[test]
        fn reopening_start_keeps_workspace_data_without_replaying_another_pages_focus() {
            let mut cache = Cache::new();
            let first = cache.page();
            let state = CommandBarUiState {
                snapshot: CommandBarOpenEvent {
                    open_id: vmux_api::command_bar::OpenId(1),
                    ..Default::default()
                },
                palette: CommandPaletteUiState {
                    open_id: vmux_api::command_bar::OpenId(1),
                    projection: vmux_api::command_bar::CommandPaletteProjection {
                        query: "kept draft".into(),
                        composer: vmux_api::command_bar::CommandPaletteComposer {
                            cwd: "/project".into(),
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                    ..Default::default()
                },
                focus: CommandBarFocusEffect { revision: 9 },
                ..Default::default()
            };
            cache
                .app
                .world_mut()
                .trigger(UiStateWrite::<CommandBarUiState>::from_event(
                    first,
                    &vmux_api::command_bar::CommandBarUiStatePatch {
                        snapshot: Some(Box::new(state.snapshot)),
                        palette: Some(Box::new(state.palette)),
                        focus: Some(state.focus),
                        ..Default::default()
                    },
                ));
            cache.app.update();
            let mut selected = FocusPage::new();
            selected.receive(&cache.take(first));
            assert_eq!(
                selected.host.focused.borrow().len(),
                1,
                "live focus must still be delivered"
            );
            cache.app.world_mut().despawn(first);
            let reopened = cache.page();
            cache.app.world_mut().trigger(UiInput {
                webview: reopened,
                payload: vmux_api::PageReady {},
            });
            cache.app.update();
            cache.app.update();
            let bytes = cache.take(reopened);
            let frame = rkyv::from_bytes::<
                UiStateFrame<CommandBarUiState, vmux_api::command_bar::CommandBarUiStatePatch>,
                rkyv::rancor::Error,
            >(&bytes)
            .unwrap();
            let UiStateFrame::Snapshot(restored) = frame else {
                panic!("cache restoration must provide a snapshot");
            };
            assert_eq!(restored.palette.projection.query, "kept draft");
            assert_eq!(restored.palette.projection.composer.cwd, "/project");
            let mut spare = FocusPage::new();
            spare.receive(&bytes);
            assert!(
                spare.host.focused.borrow().is_empty(),
                "a cached Start cannot claim another page's caret"
            );
            cache
                .app
                .world_mut()
                .trigger(UiStateWrite::<CommandBarUiState>::from_event(
                    reopened,
                    &CommandBarFocusEffect { revision: 1 },
                ));
            cache.app.update();
            spare.receive(&cache.take(reopened));
            assert_eq!(
                *spare.host.focused.borrow(),
                [PROMPT_INPUT_ID],
                "a new page's first focus request cannot be shadowed by cached revision 9"
            );
            assert_eq!(selected.host.focused.borrow().len(), 1);
        }
    }
}
