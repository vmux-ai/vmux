use dioxus::prelude::*;
use vmux_api::page_location::PageLocationUiState;
use vmux_contract::event::{ExplorerGoto, NoteBlock, OutlineRow};
use vmux_ui::hooks::{UiStateBinding, send};
use vmux_ui::scroll::{
    ScrollIntoView, SectionNavigated, SectionNavigation, SectionSynced, use_section_navigation,
};
use vmux_ui::transport::HostEffect;

use super::SCROLL_ID;
use super::note::NoteBlockIndex;

#[derive(Clone, Copy)]
pub(super) struct OutlineNavigation {
    pub(super) sections: SectionNavigation,
    pub(super) note: Memo<bool>,
    pub(super) blocks: Memo<Vec<NoteBlock>>,
    rows: Memo<Vec<OutlineRow>>,
    path: Memo<String>,
    pub(super) line: Signal<Option<u32>>,
    measuring: Signal<bool>,
    pending: Signal<bool>,
}

pub(super) fn use_outline_navigation(
    note: Memo<bool>,
    blocks: Memo<Vec<NoteBlock>>,
    rows: Memo<Vec<OutlineRow>>,
    path: Memo<String>,
) -> OutlineNavigation {
    let navigation = OutlineNavigation {
        sections: use_section_navigation(),
        note,
        blocks,
        rows,
        path,
        line: use_signal(|| None),
        measuring: use_signal(|| false),
        pending: use_signal(|| false),
    };
    let location = use_context::<UiStateBinding<PageLocationUiState>>().state;
    let mut scope = use_signal(String::new);
    use_effect(move || {
        let path = path();
        if *scope.peek() == path {
            return;
        }
        scope.set(path);
        let () = navigation.sections.into();
        let mut line = navigation.line;
        line.set(None);
    });
    let mut applied = use_signal(String::new);
    use_effect(move || {
        let request = (navigation.sections.reveal)();
        note.read();
        blocks.read();
        let key = format!("{}\0{}\0{}", path(), request.revision, request.target);
        if request.target.is_empty() || *applied.peek() == key {
            return;
        }
        applied.set(key);
        if note() {
            let _ = bool::from(HostEffect::ScrollSection {
                container: SCROLL_ID.into(),
                element: request.target,
                behavior: request.behavior,
            });
        }
    });
    use_effect(move || {
        let fragment = location.read().fragment.clone();
        path.read();
        note.read();
        blocks.read();
        if let Some(line) = fragment
            .strip_prefix('L')
            .and_then(|rest| rest.split([':', '-']).next())
            .and_then(|value| value.parse::<u32>().ok())
            .and_then(|value| value.checked_sub(1))
        {
            let target = if !note() {
                Some(format!("file-line-{line}"))
            } else {
                NoteBlockIndex::from((blocks.read().as_slice(), line))
                    .0
                    .map(|index| format!("note-block-{index}"))
            };
            if let Some(target) = target
                && SectionSynced::from((navigation.sections, fragment.as_str(), target)).0
            {
                let mut current = navigation.line;
                current.set(Some(line));
                if !note() {
                    let _ = send(&ExplorerGoto {
                        path: String::new(),
                        line,
                    });
                }
            }
        } else if fragment.is_empty() {
            let _ = SectionSynced::from((navigation.sections, "", String::new()));
        }
    });
    use_effect(move || {
        note.read();
        rows.read();
        blocks.read();
        path.read();
        let () = From::from(OutlineMeasure(navigation));
    });
    use_context_provider(|| navigation);
    navigation
}

pub(super) struct OutlineFollow(pub(super) OutlineNavigation, pub(super) u32);

impl From<OutlineFollow> for () {
    fn from(OutlineFollow(mut navigation, line): OutlineFollow) -> Self {
        let Some(section) = Option::from(InnermostSection(&navigation.rows.read(), line)) else {
            return;
        };
        if *navigation.line.peek() != Some(line) {
            navigation.line.set(Some(line));
        }
        let target = if !(navigation.note)() {
            Some(format!("file-line-{section}"))
        } else {
            NoteBlockIndex::from((navigation.blocks.read().as_slice(), section))
                .0
                .map(|index| format!("note-block-{index}"))
        };
        if let Some(target) = target {
            let _ = SectionNavigated::from((
                navigation.sections,
                target,
                format!("L{}", section.saturating_add(1)),
                false,
            ));
        }
    }
}

pub(super) struct OutlineMeasure(pub(super) OutlineNavigation);

impl From<OutlineMeasure> for () {
    fn from(OutlineMeasure(mut navigation): OutlineMeasure) -> Self {
        if !(navigation.note)() {
            return;
        }
        if *navigation.measuring.peek() {
            navigation.pending.set(true);
            return;
        }
        navigation.measuring.set(true);
        let path = (navigation.path)();
        spawn(async move {
            let line = ScrollIntoView(SCROLL_ID).await;
            navigation.measuring.set(false);
            if (navigation.path)() == path
                && (navigation.note)()
                && let Some(line) = line
            {
                let () = From::from(OutlineFollow(navigation, line));
            }
            if *navigation.pending.peek() {
                navigation.pending.set(false);
                let () = From::from(OutlineMeasure(navigation));
            }
        });
    }
}

#[derive(Clone, Copy)]
struct InnermostSection<'a>(&'a [OutlineRow], u32);

impl From<InnermostSection<'_>> for Option<u32> {
    fn from(query: InnermostSection<'_>) -> Self {
        query
            .0
            .iter()
            .rfind(|row| row.line <= query.1 && query.1 <= row.end_line)
            .map(|row| row.line)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::future::{Future, ready};
    use std::pin::pin;
    use std::rc::Rc;
    use std::task::{Context, Waker};

    use dioxus::core::{Mutation, VirtualDom};
    use dioxus::html::{
        EventData, SerializedHtmlEventConverter, SerializedMouseData, SerializedScrollData,
        set_event_converter,
    };
    use rkyv::rancor::Error as RkyvError;
    use vmux_api::page_location::PageLocationRequest;
    use vmux_api::{BinEvent, UiStateFrame};
    use vmux_contract::event::{NoteBlockKind, NoteInline};
    use vmux_ui::hooks::use_ui_state;
    use vmux_ui::transport::{BytesListener, HostBinding, HostEffect, HostMeasurement, PageHost};

    use super::*;

    #[derive(Default)]
    struct NoteHost {
        section: Cell<u32>,
        locations: RefCell<Vec<String>>,
        scrolls: RefCell<Vec<(String, ScrollBehavior)>>,
        listeners: RefCell<Vec<BytesListener>>,
    }

    impl NoteHost {
        fn binding(self: &Rc<Self>) -> HostBinding {
            let send_host = Rc::clone(self);
            let listen_host = Rc::clone(self);
            let measure_host = Rc::clone(self);
            let effect_host = Rc::clone(self);
            HostBinding::from(PageHost {
                send: Box::new(move |id, bytes| {
                    assert_ne!(
                        id,
                        ExplorerGoto::id(),
                        "following a Note must preserve the caret"
                    );
                    if id == PageLocationRequest::id() {
                        let request =
                            rkyv::from_bytes::<PageLocationRequest, RkyvError>(bytes).unwrap();
                        send_host.locations.borrow_mut().push(request.fragment);
                    }
                    Ok(())
                }),
                listen: Box::new(move |id, listener| {
                    if id == PageLocationUiState::id() {
                        listen_host.listeners.borrow_mut().push(listener);
                    }
                    Ok(())
                }),
                measure: Some(Box::new(move |query| match query {
                    HostMeasurement::SectionAtTop { .. } => {
                        Box::pin(ready(Some(measure_host.section.get())))
                    }
                    _ => Box::pin(ready(None)),
                })),
                effect: Some(Box::new(move |effect| {
                    if let HostEffect::ScrollSection {
                        container,
                        element,
                        behavior,
                    } = effect
                    {
                        assert_eq!(container, SCROLL_ID);
                        effect_host.scrolls.borrow_mut().push((element, behavior));
                    }
                })),
                ..PageHost::default()
            })
        }
    }

    #[derive(Clone, Default)]
    struct NavigationProbe(Rc<RefCell<Option<OutlineNavigation>>>);

    #[component]
    fn OutlineNote() -> Element {
        use_ui_state::<PageLocationUiState>();
        let note = use_memo(|| true);
        let blocks = use_memo(|| {
            let mut blocks = Vec::new();
            for line in [0, 10, 20] {
                blocks.push(NoteBlock {
                    start_line: line,
                    end_line: line + 1,
                    source: format!("# Section {line}"),
                    block: NoteBlockKind::Heading {
                        level: 1,
                        inlines: vec![NoteInline::Text(format!("Section {line}"))],
                    },
                });
            }
            blocks
        });
        let rows = use_memo(|| {
            [0, 10, 20]
                .into_iter()
                .map(|line| OutlineRow {
                    name: format!("Section {line}"),
                    kind: 12,
                    line,
                    end_line: if line == 20 {
                        OutlineRow::OPEN_END
                    } else {
                        line + 9
                    },
                    depth: 0,
                })
                .collect()
        });
        let path = use_memo(|| "/note.md".to_string());
        let navigation = use_outline_navigation(note, blocks, rows, path);
        *use_context::<NavigationProbe>().0.borrow_mut() = Some(navigation);
        rsx! {
            div { id: SCROLL_ID, onscroll: move |_| { let () = From::from(OutlineMeasure(navigation)); },
                button {
                    onclick: move |_| {
                        let mut navigation = navigation;
                        let target = if !(navigation.note)() {
                            Some("file-line-10".to_string())
                        } else {
                            NoteBlockIndex::from((navigation.blocks.read().as_slice(), 10))
                                .0
                                .map(|index| format!("note-block-{index}"))
                        };
                        if let Some(target) = target {
                            navigation.line.set(Some(10));
                            let _ = SectionNavigated::from((
                                navigation.sections,
                                target,
                                "L11".to_string(),
                                true,
                            ));
                            if !(navigation.note)() {
                                let _ = send(&ExplorerGoto {
                                    path: String::new(),
                                    line: 10,
                                });
                            }
                        }
                    },
                    "Section 10"
                }
            }
        }
    }

    struct NoteHarness;

    impl NoteHarness {
        fn settle(dom: &mut VirtualDom) {
            for _ in 0..8 {
                let mut context = Context::from_waker(Waker::noop());
                let _ = pin!(dom.wait_for_work()).poll(&mut context);
                dom.render_immediate_to_vec();
            }
        }

        fn location(dom: &mut VirtualDom, host: &NoteHost, fragment: &str) {
            let frame = UiStateFrame::<PageLocationUiState, PageLocationUiState>::Snapshot(
                PageLocationUiState {
                    fragment: fragment.to_string(),
                },
            );
            let bytes = rkyv::to_bytes::<RkyvError>(&frame).unwrap();
            for listener in host.listeners.borrow_mut().iter_mut() {
                listener(&bytes);
            }
            Self::settle(dom);
        }
    }

    #[test]
    fn note_outline_follows_scrolling_and_link_echoes_do_not_restart_the_scroll() {
        set_event_converter(Box::new(SerializedHtmlEventConverter));
        let host = Rc::new(NoteHost::default());
        host.section.set(10);
        let probe = NavigationProbe::default();
        let mut dom = VirtualDom::new(OutlineNote);
        dom.provide_root_context(host.binding());
        dom.provide_root_context(probe.clone());
        let initial = dom.rebuild_to_vec();
        let mut scroll = None;
        let mut click = None;
        for edit in initial.edits {
            if let Mutation::NewEventListener { name, id } = edit {
                if name == "scroll" {
                    scroll = Some(id);
                } else if name == "click" {
                    click = Some(id);
                }
            }
        }
        NoteHarness::settle(&mut dom);
        assert_eq!((probe.0.borrow().unwrap().line)(), Some(10));
        host.locations.borrow_mut().clear();
        host.section.set(20);
        let event = EventData::Scroll(SerializedScrollData {
            scroll_top: 600.0,
            scroll_left: 0.0,
            scroll_width: 800,
            scroll_height: 1200,
            client_width: 800,
            client_height: 400,
        });
        dom.runtime().handle_event(
            "scroll",
            Event::new(event.into_any(), false),
            scroll.unwrap(),
        );
        NoteHarness::settle(&mut dom);
        assert_eq!((probe.0.borrow().unwrap().line)(), Some(20));
        assert_eq!(host.locations.borrow().as_slice(), ["L21"]);
        NoteHarness::location(&mut dom, &host, "L21");
        assert!(host.scrolls.borrow().is_empty());
        for _ in 0..2 {
            let event = EventData::Mouse(SerializedMouseData::default());
            dom.runtime()
                .handle_event("click", Event::new(event.into_any(), true), click.unwrap());
            NoteHarness::settle(&mut dom);
        }
        assert_eq!(
            host.scrolls.borrow().as_slice(),
            [
                ("note-block-1".to_string(), ScrollBehavior::Smooth),
                ("note-block-1".to_string(), ScrollBehavior::Smooth),
            ]
        );
        NoteHarness::location(&mut dom, &host, "L11");
        assert_eq!(host.scrolls.borrow().len(), 2);
        NoteHarness::location(&mut dom, &host, "L1");
        assert_eq!(
            host.scrolls.borrow().last(),
            Some(&("note-block-0".to_string(), ScrollBehavior::Instant))
        );
    }
}
