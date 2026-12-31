use std::rc::Rc;

use crate::command_bar::controls::PaletteResultsPopup;
use crate::command_bar::input::{CommandBarField, PaletteInput, Readline, TypedDigit};
use crate::command_bar::modal_input::PaletteModalBox;
use crate::command_bar::readline::Edited;
use crate::command_bar::start_input::PaletteStartBox;
use crate::components::composer::{PROMPT_INPUT_ID, PromptFocus};
use crate::dom::{DomCaret, DomSelection};
use crate::focus::{Caret, FocusClaim};
use crate::hooks::{
    KeyClaimed, Unclaimed, send, use_key_claim, use_keyed_versioned_effect, use_ui_state,
    use_versioned_effect,
};
use crate::ime::{ImeKeyHandled, use_ime_guard};
use crate::prompt_recall::PromptHistoryDirection;
use crate::transport::HostEffect;
use dioxus::prelude::*;
use vmux_api::command_bar::{
    CommandBarUiState, CommandPaletteDraftRequest, CommandPaletteHighlightRequest,
    CommandPaletteHistoryMoveRequest, CommandPaletteMediaActivateRequest,
    CommandPaletteMediaDismissRequest, CommandPaletteMediaMoveRequest,
    CommandPaletteMenuActivateRequest, CommandPaletteMenuDismissRequest,
    CommandPaletteMenuMoveRequest, CommandPaletteSubmitRequest, CommandPaletteUiState,
};
use vmux_api::input::KeyContextRequest;

pub use panel::CommandBarPanel;
pub use row::ResultRow;
pub use vmux_api::command_bar::CommandPaletteSurface;

mod composer;
mod composer_controls;
mod controls;
mod input;
mod modal_input;
mod panel;
mod readline;
mod row;
mod start_input;

#[derive(Clone, Copy)]
pub struct CommandBarUi {
    pub state: Signal<CommandBarUiState>,
}

impl From<()> for CommandBarUi {
    fn from((): ()) -> Self {
        let ui = use_ui_state::<CommandBarUiState>();
        let state = ui.state;
        use_versioned_effect(
            move || {
                let revision = state().focus.revision;
                (revision != 0).then_some((revision, ()))
            },
            move |()| <()>::from(FocusClaim::from(PromptFocus(PROMPT_INPUT_ID.into()))),
        );
        Self { state }
    }
}

#[component]
pub fn CommandPalette(props: PaletteProps) -> Element {
    let surface = props.surface;
    let is_start = surface == CommandPaletteSurface::Start;
    let on_close = props.on_close;
    let on_activity = props.on_activity;

    let mut input = PaletteInput::from(());
    let tree = props.state;
    let state = use_memo(move || tree().snapshot);
    let host_state = use_memo(move || tree().palette);
    let ime = use_ime_guard();

    use_drop(move || {
        let _ = send(&KeyContextRequest { keys: Vec::new() });
    });

    use_effect(move || {
        let opened = state();
        if !is_start && opened.open_id != (input.last_focus_open_id)() {
            input.last_focus_open_id.set(opened.open_id);
            if opened.caret_at_end {
                () = <()>::from(FocusClaim {
                    caret: Caret::ToEnd,
                    ..FocusClaim::from(CommandBarField::DEFAULT.input_id)
                });
            } else {
                () = <()>::from(FocusClaim::from(CommandBarField::DEFAULT.input_id));
                let _ = bool::from(DomCaret(CommandBarField::DEFAULT.input_id));
            }
        }
    });

    use_effect(move || {
        let snapshot = host_state.read();
        let _ = snapshot.projection.query.as_str();
        let _ = snapshot.projection.selected;
        on_activity.call(());
    });

    use_keyed_versioned_effect(
        None,
        move || {
            let opened = state();
            let snapshot = host_state.read();
            if snapshot.open_id != opened.open_id || snapshot.attachment_sequence == 0 {
                return None;
            }
            Some((snapshot.open_id, snapshot.attachment_sequence, ()))
        },
        move |()| <()>::from(FocusClaim::from(PromptFocus(PROMPT_INPUT_ID.into()))),
    );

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
        let revision = projection.input_revision;
        if revision != 0 {
            let (last_open_id, last_revision) = (input.last_host_input)();
            if last_open_id != opened.open_id {
                input.last_host_input.set((opened.open_id, revision));
            } else if revision > last_revision {
                input.last_host_input.set((opened.open_id, revision));
                let _ = bool::from(HostEffect::CaretToEnd {
                    element: input_id.to_string(),
                });
            }
        }
    });
    use_keyed_versioned_effect(
        None,
        move || {
            let opened = state();
            let snapshot = host_state.read();
            if snapshot.open_id != opened.open_id || snapshot.projection.close_revision == 0 {
                return None;
            }
            Some((snapshot.open_id, snapshot.projection.close_revision, ()))
        },
        move |()| on_close.call(()),
    );
    let keys = use_key_claim(Unclaimed::Types, move || {
        let mut context = vec!["command-bar".to_string()];
        let snapshot = host_state.read();
        if snapshot.open_id == state().open_id && bool::from(snapshot.projection.menus) {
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
    let projection = Rc::new(palette_data.projection.clone());
    let canonical_q = projection.query.clone();
    let url_presentation = vmux_api::UrlPresentation::from(canonical_q.as_str());
    let q = if is_start {
        canonical_q.clone()
    } else {
        url_presentation.as_ref().to_string()
    };
    let file_only = q.trim_start().starts_with('@');
    let ghost_text = if is_start {
        projection.ghost.clone()
    } else {
        let full = format!("{canonical_q}{}", projection.ghost);
        vmux_api::UrlPresentation::from(full.as_str())
            .as_ref()
            .strip_prefix(url_presentation.as_ref())
            .unwrap_or_default()
            .to_string()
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
        let _ = bool::from(HostEffect::ScrollIntoView {
            element: format!("command-bar-item-{}", snapshot.projection.selected),
        });
    });

    use_effect(move || {
        let snapshot = host_state.read();
        if snapshot.open_id != state().open_id {
            return;
        }
        let _ = bool::from(HostEffect::ScrollIntoView {
            element: format!("prompt-media-item-{}", snapshot.media_selected),
        });
    });

    let workspace_selection = tree().workspace_selection;

    let start_keydown = {
        let projection = projection.clone();
        let query = q.clone();
        move |e: KeyboardEvent| {
            if let Ok(edited) = Edited::try_from((
                Readline {
                    input_id: PROMPT_INPUT_ID,
                },
                &e,
                keys,
                query.as_str(),
                projection.ghost.as_str(),
            )) {
                let _ = send(&CommandPaletteDraftRequest {
                    open_id: state().open_id,
                    query: edited.value,
                    start: is_start,
                });
                return;
            }
            if e.key() == Key::Tab {
                let _ = KeyClaimed::from((&keys, &e, |_| false));
                return;
            }

            let ctrl = e.modifiers().contains(Modifiers::CONTROL);
            if !ctrl
                && projection.numbered
                && query.trim().is_empty()
                && let Ok(TypedDigit(digit)) = TypedDigit::try_from(&e)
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

            if bool::from(projection.menus) {
                let handled = direction.is_some()
                    || e.key() == Key::Enter && !e.modifiers().shift()
                    || e.key() == Key::Escape
                    || ctrl && e.code() == Code::KeyC;
                if !handled {
                    return;
                }
                e.prevent_default();
                if keys.resolves {
                    let _ = KeyClaimed::from((&keys, &e, |_| false));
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
                if keys.resolves && handled {
                    let _ = KeyClaimed::from((&keys, &e, |_| false));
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
                true => direction.map(|next| {
                    if next {
                        PromptHistoryDirection::Newer
                    } else {
                        PromptHistoryDirection::Older
                    }
                }),
                false => {
                    let DomSelection { start, end } = DomSelection::from(PROMPT_INPUT_ID);
                    let entering = go_up && projection.selected == 0;
                    entering
                        .then(|| {
                            PromptHistoryDirection::try_from((
                                e.key().to_string().as_str(),
                                ctrl,
                                query.as_str(),
                                start,
                                end,
                            ))
                            .ok()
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
                let _ = KeyClaimed::from((&keys, &e, |_| false));
            } else if go_up {
                let _ = KeyClaimed::from((&keys, &e, |_| false));
            } else if e.key() == Key::Escape || (ctrl && e.code() == Code::KeyC) {
                let _ = KeyClaimed::from((&keys, &e, |_| false));
            } else if e.key() == Key::Enter && !e.modifiers().shift() {
                e.prevent_default();
                if keys.resolves {
                    let _ = KeyClaimed::from((&keys, &e, |_| false));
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
            if ImeKeyHandled::from((ime, &e)).0 {
                return;
            }
            if let Ok(edited) = Edited::try_from((
                Readline {
                    input_id: CommandBarField::INPUT_ID,
                },
                &e,
                keys,
                query.as_str(),
                ghost.as_str(),
            )) {
                let _ = send(&CommandPaletteDraftRequest {
                    open_id: state().open_id,
                    query: String::from(vmux_api::UrlPresentationEdit {
                        presentation: &vmux_api::UrlPresentation::from(canonical.as_str()),
                        edited: &edited.value,
                    }),
                    start: is_start,
                });
                return;
            }
            if e.key() == Key::Escape && !bool::from(projection.menus) {
                e.prevent_default();
                on_close.call(());
                return;
            }
            let ctrl = e.modifiers().contains(Modifiers::CONTROL);
            if !ctrl
                && projection.numbered
                && query.trim().is_empty()
                && let Ok(TypedDigit(digit)) = TypedDigit::try_from(&e)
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
                if keys.resolves {
                    let _ = KeyClaimed::from((&keys, &e, |_| false));
                } else {
                    let _ = send(&CommandPaletteSubmitRequest {
                        open_id: state().open_id,
                    });
                }
                return;
            }
            let _ = KeyClaimed::from((&keys, &e, |_| false));
        }
    };
    let on_send = move |_| {
        let _ = send(&CommandPaletteSubmitRequest {
            open_id: state().open_id,
        });
    };

    rsx! {
        div { class: "relative",
            if is_start {
                PaletteStartBox {
                    open_id: state_val.open_id,
                    is_start,
                    q: q.clone(),
                    ghost_text: ghost_text.clone(),
                    projection: (*projection).clone(),
                    palette_data: palette_data.clone(),
                    workspace_selection_pending: workspace_selection.pending,
                    workspace_selection_error: workspace_selection.error.clone(),
                    on_keydown: start_keydown,
                    on_send,
                }
            } else {
                PaletteModalBox {
                    open_id: state_val.open_id,
                    is_start,
                    q: q.clone(),
                    canonical_q: canonical_q.clone(),
                    ghost_text: ghost_text.clone(),
                    file_only,
                    projection: (*projection).clone(),
                    controls: state_val.controls.clone(),
                    ime,
                    on_keydown: modal_keydown,
                }
            }
            PaletteResultsPopup {
                open_id: state_val.open_id,
                is_start,
                q,
                projection: (*projection).clone(),
                media_menu_open,
                media_sel,
                media_loading,
                media_options,
            }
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
    use crate::transport::{BytesListener, HostBinding, HostEffect, PageHost};
    use rkyv::rancor;
    use std::cell::RefCell;
    use vmux_api::command_bar::{
        CommandBarFocusEffect, CommandBarOpenEvent, CommandBarUiStatePatch, OpenId,
    };
    use vmux_api::{BinEvent, UiStateFrame};

    #[component]
    fn StartFocusFixture() -> Element {
        let state = CommandBarUi::from(()).state;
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

    impl FocusHost {
        fn binding(self: &Rc<Self>) -> HostBinding {
            let listen_host = Rc::clone(self);
            let effect_host = Rc::clone(self);
            HostBinding::from(PageHost {
                listen: Box::new(move |id, listener| {
                    if id == CommandBarUiState::id() {
                        listen_host.listeners.borrow_mut().push(listener);
                    }
                    Ok(())
                }),
                effect: Some(Box::new(move |effect| {
                    if let HostEffect::Focus { element } = effect {
                        effect_host.focused.borrow_mut().push(element);
                    }
                })),
                ..PageHost::default()
            })
        }
        fn receive(&self, bytes: &[u8]) {
            for listener in &mut *self.listeners.borrow_mut() {
                listener(bytes);
            }
        }

        fn publish(&self, open_id: u64, focus: u64) {
            let frame = UiStateFrame::<CommandBarUiState, CommandBarUiStatePatch>::Snapshot(
                CommandBarUiState {
                    snapshot: CommandBarOpenEvent {
                        open_id: OpenId(open_id),
                        ..Default::default()
                    },
                    palette: CommandPaletteUiState {
                        open_id: OpenId(open_id),
                        ..Default::default()
                    },
                    focus: CommandBarFocusEffect { revision: focus },
                    ..Default::default()
                },
            );
            let bytes = rkyv::to_bytes::<rancor::Error>(&frame).unwrap();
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
            let mut dom = VirtualDom::new(StartFocusFixture);
            dom.provide_root_context(host.binding());
            dom.rebuild_in_place();
            dom.render_immediate_to_vec();
            dom.render_immediate_to_vec();
            Self { host, dom }
        }

        fn publish(&mut self, open_id: u64, focus: u64) {
            self.host.publish(open_id, focus);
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
}
