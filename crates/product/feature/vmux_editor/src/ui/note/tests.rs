use super::*;
use dioxus::core::{AttributeValue, Mutation, VirtualDom};
use dioxus::html::{EventData, SerializedMouseData, SerializedPointerData};
use std::{cell::RefCell, future::Future, rc::Rc};
use vmux_api::BinEvent;
use vmux_contract::event::NoteBlock;
use vmux_ui::transport::{BytesListener, HostBinding, HostMeasurement, PageHost};

impl NoteCursor {
    fn block(start_line: u32, end_line: u32) -> NoteBlock {
        NoteBlock {
            start_line,
            end_line,
            source: "text".into(),
            block: NoteBlockKind::Paragraph {
                inlines: Vec::new(),
            },
        }
    }
}

#[derive(Default)]
struct PointerHost {
    events: RefCell<Vec<String>>,
    positions: RefCell<Vec<DocumentPointerInput>>,
    measured_elements: RefCell<std::collections::HashSet<String>>,
    listeners: RefCell<Vec<BytesListener>>,
}

impl PointerHost {
    fn binding(self: &Rc<Self>) -> HostBinding {
        let send_host = Rc::clone(self);
        let listen_host = Rc::clone(self);
        let measure_host = Rc::clone(self);
        HostBinding::new(PageHost {
            send: Box::new(move |id, bytes| {
                send_host.events.borrow_mut().push(id.to_string());
                if id == DocumentPointerInput::id() {
                    send_host.positions.borrow_mut().push(
                        rkyv::from_bytes::<DocumentPointerInput, rkyv::rancor::Error>(bytes)
                            .unwrap(),
                    );
                }
                Ok(())
            }),
            listen: Box::new(move |id, listener| {
                if id == vmux_contract::event::FileUiState::id() {
                    listen_host.listeners.borrow_mut().push(listener);
                }
                Ok(())
            }),
            measure: Some(Box::new(move |query| match query {
                HostMeasurement::TextOffsetAt { element, .. } => {
                    measure_host
                        .events
                        .borrow_mut()
                        .push(format!("measure:{element}"));
                    Box::pin(std::future::ready(
                        (element == "note-block-0"
                            || measure_host.measured_elements.borrow().contains(&element))
                        .then_some(8),
                    ))
                }
                _ => Box::pin(std::future::ready(None)),
            })),
            ..PageHost::default()
        })
    }
    fn publish(&self, revision: u64) {
        let mut state = vmux_contract::event::FileUiState::default();
        state.document.meta = Some(vmux_contract::event::FileMetaEvent {
            revision,
            path: "note.md".into(),
            abs_path: "/note.md".into(),
            kind: vmux_contract::event::FileDocumentKind::Markdown,
            language: "Markdown".into(),
            total_lines: 5,
            indent: Default::default(),
            line_ending: Default::default(),
            encoding: Default::default(),
        });
        let frame = vmux_api::UiStateFrame::<
            vmux_contract::event::FileUiState,
            <vmux_contract::event::FileUiState as vmux_api::UiState>::Update,
        >::Snapshot(state);
        let bytes = rkyv::to_bytes::<rkyv::rancor::Error>(&frame).unwrap();
        for listener in self.listeners.borrow_mut().iter_mut() {
            listener(&bytes);
        }
    }
}

#[component]
fn ClickableNote() -> Element {
    let blocks = use_memo(|| {
        vec![NoteBlock {
            start_line: 3,
            end_line: 4,
            source: "日本 `code` end".to_string(),
            block: NoteBlockKind::Paragraph {
                inlines: vec![
                    vmux_contract::event::NoteInline::Text("日本 ".to_string()),
                    vmux_contract::event::NoteInline::Code("code".to_string()),
                    vmux_contract::event::NoteInline::Text(" end".to_string()),
                ],
            },
        }]
    });
    let active = use_memo(|| None);
    let editing = use_memo(|| false);
    let line = use_memo(|| None);
    super::super::state::FileUi::use_root();
    let cursor = NoteCursor::new(active, editing, line);
    if let Some(capture) = try_consume_context::<Rc<RefCell<Option<NoteCursor>>>>() {
        *capture.borrow_mut() = Some(cursor);
    }
    let source_cursor = use_signal(vmux_api::editor::CursorPos::default);
    let selections = use_signal(Vec::new);
    let markers = use_signal(HashMap::new);
    let dragging = use_signal(|| false);
    rsx! { NoteBlockView {
        note_blocks: blocks, diff_markers: markers, index: 0, editing: false,
        source_cursor, source_selections: selections, note_diff_marker: None,
        keymap: vmux_api::editor::KeymapKind::Vim, note_cursor: cursor,
        note_dragging: dragging, comp_open: false, comp_filtered: Vec::new(), comp_sel_clamped: 0,
    } }
}

#[test]
fn one_click_measures_the_rendered_block_before_activating_the_note() {
    dioxus::html::set_event_converter(Box::new(dioxus::html::SerializedHtmlEventConverter));
    let host = Rc::new(PointerHost::default());
    let mut dom = VirtualDom::new(ClickableNote);
    dom.provide_root_context(host.binding());
    let initial = dom.rebuild_to_vec();
    let target = initial
        .edits
        .iter()
        .find_map(|edit| match edit {
            Mutation::NewEventListener { name, id } if name == "click" => Some(*id),
            _ => None,
        })
        .unwrap();
    dom.render_immediate_to_vec();
    host.events.borrow_mut().clear();
    let data = EventData::Mouse(SerializedMouseData::default());
    dom.runtime()
        .handle_event("click", Event::new(data.into_any(), true), target);
    let mut context = std::task::Context::from_waker(std::task::Waker::noop());
    let _ = std::pin::pin!(dom.wait_for_work()).poll(&mut context);
    dom.render_immediate_to_vec();
    assert_eq!(
        host.events.borrow().as_slice(),
        [
            "measure:note-block-0",
            FileNoteEditRequest::id(),
            DocumentPointerInput::id()
        ]
    );
    let positions = host.positions.borrow();
    assert_eq!(positions.len(), 1);
    assert_eq!((positions[0].line, positions[0].col), (3, 12));
}

#[test]
fn a_retained_note_pointer_handler_cannot_activate_a_replaced_document() {
    let host = Rc::new(PointerHost::default());
    let captured = Rc::new(RefCell::new(None::<NoteCursor>));
    let mut dom = VirtualDom::new(ClickableNote);
    dom.provide_root_context(host.binding());
    dom.provide_root_context(captured.clone());
    dom.rebuild_to_vec();
    dom.render_immediate_to_vec();
    host.publish(7);
    dom.render_immediate_to_vec();
    let previous = captured.borrow().unwrap();
    host.publish(8);
    dom.render_immediate_to_vec();
    let current = captured.borrow().unwrap();
    host.events.borrow_mut().clear();
    dom.runtime().in_scope(dioxus::core::ScopeId::ROOT, || {
        previous.place_rendered(
            0,
            3,
            "日本 `code` end".into(),
            ClientPoint::new(0.0, 0.0),
            false,
        );
    });
    let mut context = std::task::Context::from_waker(std::task::Waker::noop());
    let _ = std::pin::pin!(dom.wait_for_work()).poll(&mut context);
    dom.render_immediate_to_vec();
    assert!(host.positions.borrow().is_empty());
    assert!(
        !host
            .events
            .borrow()
            .iter()
            .any(|event| event == FileNoteEditRequest::id())
    );
    dom.runtime().in_scope(dioxus::core::ScopeId::ROOT, || {
        current.place_rendered(
            0,
            3,
            "日本 `code` end".into(),
            ClientPoint::new(0.0, 0.0),
            false,
        );
    });
    let _ = std::pin::pin!(dom.wait_for_work()).poll(&mut context);
    dom.render_immediate_to_vec();
    let positions = host.positions.borrow();
    assert_eq!(positions.len(), 1);
    assert_eq!(
        (positions[0].revision, positions[0].line, positions[0].col),
        (8, 3, 12)
    );
}

#[component]
fn EditingList() -> Element {
    let blocks = use_memo(|| {
        vec![NoteBlock {
            start_line: 3,
            end_line: 5,
            source: "- first\n- 日本 `code` end".to_string(),
            block: NoteBlockKind::List {
                ordered: false,
                start: 1,
                items: vec![
                    vmux_contract::event::NoteListItem {
                        source_line: 3,
                        task: None,
                        blocks: vec![NoteBlockKind::Paragraph {
                            inlines: vec![vmux_contract::event::NoteInline::Text(
                                "first".to_string(),
                            )],
                        }],
                    },
                    vmux_contract::event::NoteListItem {
                        source_line: 4,
                        task: None,
                        blocks: vec![NoteBlockKind::Paragraph {
                            inlines: vec![
                                vmux_contract::event::NoteInline::Text("日本 ".to_string()),
                                vmux_contract::event::NoteInline::Code("code".to_string()),
                                vmux_contract::event::NoteInline::Text(" end".to_string()),
                            ],
                        }],
                    },
                ],
            },
        }]
    });
    let active = use_memo(|| Some(0));
    let editing = use_memo(|| true);
    let line = use_memo(|| Some(3));
    super::super::state::FileUi::use_root();
    let cursor = NoteCursor::new(active, editing, line);
    let source_cursor = use_signal(|| vmux_api::editor::CursorPos {
        line: 3,
        col: 2,
        ..Default::default()
    });
    let selections = use_signal(Vec::new);
    let markers = use_signal(HashMap::new);
    let dragging = use_signal(|| false);
    rsx! { NoteBlockView {
        note_blocks: blocks, diff_markers: markers, index: 0, editing: true,
        source_cursor, source_selections: selections, note_diff_marker: None,
        keymap: vmux_api::editor::KeymapKind::Vim, note_cursor: cursor,
        note_dragging: dragging, comp_open: false, comp_filtered: Vec::new(), comp_sel_clamped: 0,
    } }
}

#[test]
fn clicking_another_list_item_uses_its_rendered_text_before_the_edit_overlay_exists() {
    dioxus::html::set_event_converter(Box::new(dioxus::html::SerializedHtmlEventConverter));
    let host = Rc::new(PointerHost::default());
    let mut dom = VirtualDom::new(EditingList);
    dom.provide_root_context(host.binding());
    let initial = dom.rebuild_to_vec();
    let mut identifiers = HashMap::new();
    for edit in &initial.edits {
        if let Mutation::SetAttribute {
            name: "id",
            value: AttributeValue::Text(value),
            id,
            ..
        } = edit
        {
            identifiers.insert(value.to_string(), *id);
            if value.starts_with("note-list-line-") {
                host.measured_elements
                    .borrow_mut()
                    .insert(value.to_string());
            }
        }
    }
    assert!(!identifiers.contains_key("note-line-4"));
    let item = identifiers["note-list-line-4"];
    let block = identifiers["note-block-0"];
    dom.render_immediate_to_vec();
    host.events.borrow_mut().clear();
    let mut pointer = serde_json::to_value(SerializedMouseData::default()).unwrap();
    let properties = pointer.as_object_mut().unwrap();
    for (name, value) in [
        ("pointer_id", 1),
        ("width", 1),
        ("height", 1),
        ("pressure", 0),
        ("tangential_pressure", 0),
        ("tilt_x", 0),
        ("tilt_y", 0),
        ("twist", 0),
    ] {
        properties.insert(name.to_string(), value.into());
    }
    properties.insert("pointer_type".to_string(), "mouse".into());
    properties.insert("is_primary".to_string(), true.into());
    let pointer: SerializedPointerData = serde_json::from_value(pointer).unwrap();
    dom.runtime().handle_event(
        "pointerdown",
        Event::new(EventData::Pointer(pointer).into_any(), true),
        item,
    );
    dom.runtime().handle_event(
        "click",
        Event::new(
            EventData::Mouse(SerializedMouseData::default()).into_any(),
            true,
        ),
        block,
    );
    let mut context = std::task::Context::from_waker(std::task::Waker::noop());
    let _ = std::pin::pin!(dom.wait_for_work()).poll(&mut context);
    dom.render_immediate_to_vec();
    assert_eq!(
        host.positions
            .borrow()
            .iter()
            .map(|position| (position.line, position.col))
            .collect::<Vec<_>>(),
        [(4, 14)]
    );
    assert!(
        host.events
            .borrow()
            .iter()
            .any(|event| event == "measure:note-list-line-4")
    );
}

#[test]
fn a_blank_source_line_gets_its_own_visual_slot() {
    let blocks = vec![NoteCursor::block(1, 2), NoteCursor::block(4, 5)];

    assert_eq!(NoteCursor::blank_line_slot(&blocks, 0), Some(0));
    assert_eq!(NoteCursor::blank_line_slot(&blocks, 2), Some(1));
    assert_eq!(NoteCursor::blank_line_slot(&blocks, 5), Some(2));
    assert_eq!(NoteCursor::blank_line_slot(&blocks, 1), None);
    assert_eq!(NoteCursor::blank_line_slot(&blocks, 4), None);
}
