use crate::ui::controls::PaletteResultsPopup;
use crate::ui::input::{CommandBarField, PaletteInput, Readline, TypedDigit};
use crate::ui::modal_input::PaletteModalBox;
use crate::ui::start_input::PaletteStartBox;
use dioxus::prelude::*;
use vmux_api::command_bar::{
    CommandBarUiState, CommandPaletteDraftRequest, CommandPaletteHighlightRequest,
    CommandPaletteHistoryMoveRequest, CommandPaletteMediaActivateRequest,
    CommandPaletteMediaDismissRequest, CommandPaletteMediaMoveRequest,
    CommandPaletteMenuActivateRequest, CommandPaletteMenuDismissRequest,
    CommandPaletteMenuMoveRequest, CommandPaletteSubmitRequest, CommandPaletteUiState,
};
use vmux_api::input::KeyContextRequest;
use vmux_ui::components::composer::{PROMPT_INPUT_ID, PromptFocus};
use vmux_ui::dom::DomSelection;
use vmux_ui::hooks::Unclaimed;
use vmux_ui::hooks::{send, use_key_claim, use_ui_state};
use vmux_ui::ime::use_ime_guard;
use vmux_ui::prompt_recall::PromptHistoryDirection;
use vmux_ui::scroll::ScrollIntoView;

use crate::CommandPaletteSurface;

pub use panel::CommandBarPanel;
pub use row::ResultRow;

mod composer;
mod composer_controls;
mod controls;
mod input;
mod modal_input;
mod panel;
mod readline;
mod row;
mod start_input;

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

    let workspace_selection = tree().workspace_selection;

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
                    on_composition_start: move |_| ime.start(),
                    on_composition_end: move |_| ime.commit(),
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
