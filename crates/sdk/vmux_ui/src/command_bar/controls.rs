use crate::command_bar::row::ResultRow;
use crate::components::prompt_box::{PromptPopup, PromptPopupPlacement};
use crate::components::prompt_media_options::PromptMediaOptions;
use crate::hooks::send;
use crate::i18n::translate;
use crate::icon::{BuiltinIconView, LineIcon, LineIconView};
use dioxus::prelude::*;
use vmux_api::command_bar::{
    CommandBarControl, CommandPaletteActivateRequest, CommandPaletteHighlightRequest,
    CommandPaletteMediaActivateRequest, CommandPaletteMediaHighlightRequest,
    CommandPaletteProjection, InvokeRequest, OpenId, PaletteGlyph, PaletteMode,
};
use vmux_api::prompt_media::PromptMediaOption;

#[component]
pub(super) fn PaletteResultsPopup(
    open_id: OpenId,
    is_start: bool,
    q: String,
    projection: CommandPaletteProjection,
    media_menu_open: bool,
    media_sel: usize,
    media_loading: bool,
    media_options: Vec<PromptMediaOption>,
) -> Element {
    rsx! {
        if !bool::from(projection.menus) && media_menu_open {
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
                            open_id,
                            index: index as u32,
                        });
                    },
                    on_select: move |index| {
                        let _ = send(&CommandPaletteMediaActivateRequest {
                            open_id,
                            index: Some(index as u32),
                        });
                    },
                }
            }
        }
        if !bool::from(projection.menus) && !media_menu_open && !projection.rows.is_empty() {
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
                                open_id,
                                index: i as u32,
                            });
                        },
                        on_hover: move |_| {
                            if is_start {
                                let _ = send(&CommandPaletteHighlightRequest {
                                    open_id,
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

#[component]
pub(super) fn PaletteModeChip(mode: PaletteMode, label: String) -> Element {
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
pub(super) fn PaletteGlyphIcon(glyph: PaletteGlyph) -> Element {
    let class = "h-4 w-4 shrink-0 text-muted-foreground".to_string();
    match glyph {
        PaletteGlyph::Command => rsx! {
            span { class: "select-none font-mono text-base text-muted-foreground", ">_" }
        },
        PaletteGlyph::Path => rsx! { LineIconView { icon: LineIcon::File, class } },
        PaletteGlyph::Url => rsx! { LineIconView { icon: LineIcon::Globe, class } },
        PaletteGlyph::Search => rsx! { LineIconView { icon: LineIcon::Search, class } },
    }
}

#[component]
pub(super) fn CommandBarControlButton(control: CommandBarControl) -> Element {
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
