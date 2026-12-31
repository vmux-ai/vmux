use crate::clipboard::Clipboard;
use crate::command_bar::controls::{CommandBarControlButton, PaletteGlyphIcon, PaletteModeChip};
use crate::command_bar::input::CommandBarField;
use crate::components::prompt_box::PromptBox;
use crate::dom::DomSelection;
use crate::hooks::send;
use crate::ime::{ImeComposition, ImeInput};
use crate::transport::HostEffect;
use dioxus::prelude::*;
use vmux_api::command_bar::{
    CommandBarControl, CommandPaletteDraftRequest, CommandPaletteProjection, OpenId,
};

#[component]
pub(super) fn PaletteModalBox(
    open_id: OpenId,
    is_start: bool,
    q: String,
    canonical_q: String,
    ghost_text: String,
    file_only: bool,
    projection: CommandPaletteProjection,
    controls: Vec<CommandBarControl>,
    ime: crate::ime::ImeGuard,
    on_keydown: EventHandler<KeyboardEvent>,
) -> Element {
    let canonical_for_input = canonical_q.clone();
    let canonical_for_commit = canonical_q.clone();
    rsx! {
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
                                let DomSelection { start, end } =
                                    DomSelection::from(CommandBarField::INPUT_ID);
                                if start == 0 && end == displayed.len() && canonical != displayed {
                                    event.prevent_default();
                                    let _ = bool::from(HostEffect::from(Clipboard(&canonical)));
                                }
                            }
                        },
                        oninput: move |event| {
                            if let Some(value) = ImeInput::from((ime, event.value())).0 {
                                let _ = send(&CommandPaletteDraftRequest {
                                    open_id,
                                    query: String::from(vmux_api::UrlPresentationEdit {
                                        presentation: &vmux_api::UrlPresentation::from(
                                            canonical_for_input.as_str(),
                                        ),
                                        edited: &value,
                                    }),
                                    start: is_start,
                                });
                            }
                        },
                        oncompositionstart: move |_| {
                            let _ = ImeComposition::from((ime, true));
                        },
                        oncompositionend: move |_| {
                            if let Some(value) = ImeInput::from(ime).0 {
                                let _ = send(&CommandPaletteDraftRequest {
                                    open_id,
                                    query: String::from(vmux_api::UrlPresentationEdit {
                                        presentation: &vmux_api::UrlPresentation::from(
                                            canonical_for_commit.as_str(),
                                        ),
                                        edited: &value,
                                    }),
                                    start: is_start,
                                });
                            }
                        },
                        onkeydown: move |event| on_keydown.call(event),
                    }
                }
                for control in controls {
                    CommandBarControlButton { control }
                }
            }
        }
    }
}
