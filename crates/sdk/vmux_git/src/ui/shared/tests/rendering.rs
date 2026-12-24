#![allow(non_snake_case)]

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::core::{AttributeValue, Mutation, Mutations, VirtualDom};
use dioxus::html::{EventData, SerializedMouseData, SerializedScrollData};
use dioxus::prelude::*;
use vmux_api::BinEvent;
use vmux_ui::hooks::EventListenerError;
use vmux_ui::i18n::translate;
use vmux_ui::scroll::Target;
use vmux_ui::transport::{BytesListener, HostBinding, PageHost};

use crate::event::{
    DiffKind, DiffLine, GitDiffRow, GitDiffSeekRequest, GitDiffViewport, StyledSpan,
};

use super::super::DiffView;

#[derive(Default)]
struct ScrollRequests(
    RefCell<Vec<(String, f64)>>,
    RefCell<Vec<(String, f64)>>,
    RefCell<Vec<String>>,
);

#[derive(Clone, Default)]
struct RevealProbe(Rc<RefCell<Option<Signal<Target>>>>);

#[derive(Default)]
struct ReadRequests(RefCell<Vec<(String, Vec<u8>)>>);

impl PageHost for ReadRequests {
    fn send(&self, id: &str, bytes: &[u8]) -> Result<(), EventListenerError> {
        self.0.borrow_mut().push((id.to_string(), bytes.to_vec()));
        Ok(())
    }

    fn listen(&self, _: &str, _: BytesListener) -> Result<(), EventListenerError> {
        Ok(())
    }
}

impl PageHost for ScrollRequests {
    fn send(&self, _: &str, _: &[u8]) -> Result<(), EventListenerError> {
        Ok(())
    }

    fn listen(&self, _: &str, _: BytesListener) -> Result<(), EventListenerError> {
        Ok(())
    }

    fn scroll_element_to(&self, element: &str, top: f64) {
        self.0.borrow_mut().push((element.to_string(), top));
    }

    fn scroll_element_to_smooth(&self, element: &str, top: f64) {
        self.1.borrow_mut().push((element.to_string(), top));
    }

    fn animate_height(&self, element: &str, _: u32) {
        self.2.borrow_mut().push(element.to_string());
    }
}

struct DiffScrollFixture;

impl DiffScrollFixture {
    fn folding_viewport() -> Option<GitDiffViewport> {
        let mut viewport = Self::viewport().unwrap();
        for (index, path) in [(0, "first.rs"), (1_001, "second.rs")] {
            viewport.lines.insert(
                index,
                DiffLine {
                    kind: DiffKind::Hunk,
                    old_no: None,
                    new_no: None,
                    hunk: None,
                    spans: vec![StyledSpan {
                        text: path.to_string(),
                        light_fg: [0; 3],
                        dark_fg: [0; 3],
                        bold: false,
                        italic: false,
                    }],
                },
            );
        }
        viewport.total_lines = 2_002;
        Some(viewport)
    }

    fn folding_rows() -> Vec<GitDiffRow> {
        let mut rows = Vec::new();
        for number in 0..2_002 {
            rows.push(GitDiffRow::Line(number));
        }
        rows
    }

    fn viewport() -> Option<GitDiffViewport> {
        let mut lines = Vec::new();
        for number in 0..2_000 {
            lines.push(DiffLine {
                kind: DiffKind::Add,
                old_no: None,
                new_no: Some(number + 1),
                hunk: None,
                spans: vec![StyledSpan {
                    text: format!("source-row-{number}"),
                    light_fg: [0; 3],
                    dark_fg: [0; 3],
                    bold: false,
                    italic: false,
                }],
            });
        }
        Some(GitDiffViewport {
            generation: 1,
            revision: 1,
            first_line: 0,
            total_lines: 2_000,
            has_more: false,
            lines,
            markers: Vec::new(),
            error: String::new(),
        })
    }

    fn rows() -> Vec<GitDiffRow> {
        let mut rows = Vec::new();
        for number in 0..2_000 {
            rows.push(GitDiffRow::Line(number));
        }
        rows
    }

    fn contains_text(mutations: &Mutations, text: &str) -> bool {
        for mutation in &mutations.edits {
            if let Mutation::CreateTextNode { value, .. } = mutation
                && value == text
            {
                return true;
            }
        }
        false
    }
}

#[component]
fn ScrollingDiff() -> Element {
    let repo_root = use_signal(String::new);
    let path = use_signal(String::new);
    let viewport = use_signal(DiffScrollFixture::viewport);
    let display_rows = use_signal(DiffScrollFixture::rows);
    let rows_from = use_signal(|| Some(0));
    rsx! {
        DiffView {
            repo_root,
            path,
            viewport,
            display_rows,
            rows_from,
            loading: false,
            visible: true,
        }
    }
}

#[component]
fn InitialDiffFiles(probe: Rc<RefCell<Option<Signal<Option<GitDiffViewport>>>>>) -> Element {
    let repo_root = use_signal(String::new);
    let path = use_signal(String::new);
    let viewport = use_signal(|| None::<GitDiffViewport>);
    *probe.borrow_mut() = Some(viewport);
    let display_rows = use_memo(move || {
        let viewport = viewport.read();
        let mut rows = Vec::new();
        if let Some(viewport) = viewport.as_ref() {
            for index in 0..viewport.lines.len() {
                rows.push(GitDiffRow::Line(index as u32));
            }
        }
        rows
    });
    let rows_from = use_signal(|| None);
    let loading = viewport.read().is_none();
    rsx! { DiffView {
        repo_root, path, viewport, display_rows, rows_from, loading,
        expected_paths: vec!["first.rs".to_string(), "second.rs".to_string()],
        visible: true,
    } }
}

#[test]
fn known_files_render_pending_bodies_before_the_first_diff_viewport() {
    let requests = Rc::new(ScrollRequests::default());
    let probe = Rc::new(RefCell::new(None));
    let mut dom = VirtualDom::new_with_props(
        InitialDiffFiles,
        InitialDiffFilesProps {
            probe: Rc::clone(&probe),
        },
    );
    dom.provide_root_context(HostBinding(requests));
    let initial = dom.rebuild_to_vec();
    for path in ["first.rs", "second.rs"] {
        assert!(DiffScrollFixture::contains_text(&initial, path));
    }
    let pending = initial
        .edits
        .iter()
        .filter(|edit| {
            matches!(
                edit,
                Mutation::SetAttribute {
                    name: "aria-busy",
                    value: AttributeValue::Bool(true),
                    ..
                }
            )
        })
        .count();
    assert_eq!(pending, 2);
    dom.render_immediate_to_vec();
    let mut viewport = probe.borrow().unwrap();
    dom.runtime().in_scope(ScopeId::ROOT, || {
        viewport.set(Some(GitDiffViewport {
            generation: 1,
            revision: 1,
            first_line: 0,
            total_lines: 2,
            has_more: true,
            lines: vec![
                DiffLine {
                    kind: DiffKind::Hunk,
                    old_no: None,
                    new_no: None,
                    hunk: None,
                    spans: vec![StyledSpan {
                        text: "first.rs".to_string(),
                        light_fg: [0; 3],
                        dark_fg: [0; 3],
                        bold: false,
                        italic: false,
                    }],
                },
                DiffLine {
                    kind: DiffKind::Add,
                    old_no: None,
                    new_no: Some(1),
                    hunk: Some(1),
                    spans: vec![StyledSpan {
                        text: "first file content".to_string(),
                        light_fg: [0; 3],
                        dark_fg: [0; 3],
                        bold: false,
                        italic: false,
                    }],
                },
            ],
            markers: Vec::new(),
            error: String::new(),
        }));
    });
    let loaded = dom.render_immediate_to_vec();
    assert!(DiffScrollFixture::contains_text(
        &loaded,
        "first file content"
    ));
    assert!(loaded.edits.iter().any(|edit| matches!(
        edit,
        Mutation::SetAttribute {
            name: "aria-busy",
            value: AttributeValue::Bool(false),
            ..
        }
    )));
}

#[component]
fn FoldingDiff() -> Element {
    let repo_root = use_signal(String::new);
    let path = use_signal(String::new);
    let viewport = use_signal(DiffScrollFixture::folding_viewport);
    let display_rows = use_signal(DiffScrollFixture::folding_rows);
    let rows_from = use_signal(|| Some(0));
    let reveal_path = use_signal(Target::default);
    if let Some(probe) = try_consume_context::<RevealProbe>() {
        *probe.0.borrow_mut() = Some(reveal_path);
    }
    rsx! { DiffView {
        repo_root, path, viewport, display_rows, rows_from,
        reveal_path: Some(reveal_path.into()),
        identity: "review",
        loading: false,
        visible: true,
    } }
}

#[test]
fn file_selection_scrolls_smoothly_and_can_select_the_same_file_again() {
    dioxus::html::set_event_converter(Box::new(dioxus::html::SerializedHtmlEventConverter));
    let requests = Rc::new(ScrollRequests::default());
    let probe = RevealProbe::default();
    let mut dom = VirtualDom::new(FoldingDiff);
    dom.provide_root_context(HostBinding(requests.clone()));
    dom.provide_root_context(probe.clone());
    let initial = dom.rebuild_to_vec();
    let scroll_node = initial
        .edits
        .iter()
        .find_map(|edit| match edit {
            Mutation::NewEventListener { name, id } if name == "scroll" => Some(*id),
            _ => None,
        })
        .unwrap();
    dom.render_immediate_to_vec();
    let mut reveal = probe.0.borrow().unwrap();
    dom.runtime().in_scope(ScopeId::ROOT, || {
        reveal
            .write()
            .request("second.rs".to_string(), ScrollBehavior::Smooth)
    });
    let selected = dom.render_immediate_to_vec();
    assert!(requests.0.borrow().is_empty());
    assert_eq!(
        *requests.1.borrow(),
        vec![("git-diff-viewport".to_string(), 20_048.0)]
    );
    assert!(!DiffScrollFixture::contains_text(
        &selected,
        "source-row-1000"
    ));

    let data = EventData::Scroll(SerializedScrollData {
        scroll_top: 20_048.0,
        scroll_left: 0.0,
        scroll_width: 1_000,
        scroll_height: 40_084,
        client_width: 1_000,
        client_height: 800,
    });
    dom.runtime()
        .handle_event("scroll", Event::new(data.into_any(), false), scroll_node);
    dom.render_immediate_to_vec();
    dom.mark_all_dirty();
    dom.render_immediate_to_vec();
    assert_eq!(requests.1.borrow().len(), 1);
    dom.runtime().in_scope(ScopeId::ROOT, || {
        reveal
            .write()
            .request("second.rs".to_string(), ScrollBehavior::Smooth)
    });
    dom.render_immediate_to_vec();
    assert_eq!(requests.1.borrow().len(), 2);
}

#[test]
fn folding_and_marking_viewed_retain_the_header_without_an_unconditional_scroll() {
    dioxus::html::set_event_converter(Box::new(dioxus::html::SerializedHtmlEventConverter));
    for label in ["git-viewed", "common-collapse"] {
        let requests = Rc::new(ScrollRequests::default());
        let mut dom = VirtualDom::new(FoldingDiff);
        dom.provide_root_context(HostBinding(requests.clone()));
        let initial = dom.rebuild_to_vec();
        let scroll_node = initial
            .edits
            .iter()
            .find_map(|edit| match edit {
                Mutation::NewEventListener { name, id } if name == "scroll" => Some(*id),
                _ => None,
            })
            .unwrap();
        dom.render_immediate_to_vec();
        let data = EventData::Scroll(SerializedScrollData {
            scroll_top: 30_000.0,
            scroll_left: 0.0,
            scroll_width: 1_000,
            scroll_height: 40_084,
            client_width: 1_000,
            client_height: 800,
        });
        dom.runtime()
            .handle_event("scroll", Event::new(data.into_any(), false), scroll_node);
        let scrolled = dom.render_immediate_to_vec();
        let label = translate(label);
        let button = scrolled
            .edits
            .iter()
            .find_map(|edit| match edit {
                Mutation::SetAttribute {
                    name: "aria-label",
                    value: AttributeValue::Text(value),
                    id,
                    ..
                } if value == &label => Some(*id),
                _ => None,
            })
            .expect("the visible file header must expose its control");
        requests.0.borrow_mut().clear();
        let data = EventData::Mouse(SerializedMouseData::default());
        dom.runtime()
            .handle_event("click", Event::new(data.into_any(), true), button);
        dom.render_immediate_to_vec();

        assert!(requests.0.borrow().is_empty());
        assert_eq!(
            *requests.2.borrow(),
            vec![format!(
                "git-diff-section-{}",
                crate::DiffAnchor::from(b"second.rs".as_slice()).0
            )]
        );
    }
}

#[test]
fn scrolling_loaded_diff_renders_rows_without_another_host_update() {
    dioxus::html::set_event_converter(Box::new(dioxus::html::SerializedHtmlEventConverter));
    let mut dom = VirtualDom::new(ScrollingDiff);
    let initial = dom.rebuild_to_vec();
    let scroll_node = initial
        .edits
        .iter()
        .find_map(|mutation| match mutation {
            Mutation::NewEventListener { name, id } if name == "scroll" => Some(*id),
            _ => None,
        })
        .expect("the diff viewport must handle scroll events");
    dom.render_immediate_to_vec();
    assert!(!DiffScrollFixture::contains_text(
        &initial,
        "source-row-1000"
    ));

    let data = EventData::Scroll(SerializedScrollData {
        scroll_top: 20_000.0,
        scroll_left: 0.0,
        scroll_width: 1_000,
        scroll_height: 40_000,
        client_width: 1_000,
        client_height: 800,
    });
    dom.runtime()
        .handle_event("scroll", Event::new(data.into_any(), false), scroll_node);
    let scrolled = dom.render_immediate_to_vec();

    assert!(DiffScrollFixture::contains_text(
        &scrolled,
        "source-row-1000"
    ));
}

#[test]
fn growing_an_earlier_file_keeps_the_current_file_in_the_rendered_window() {
    dioxus::html::set_event_converter(Box::new(dioxus::html::SerializedHtmlEventConverter));
    let requests = Rc::new(ScrollRequests::default());
    let probe = Rc::new(RefCell::new(None));
    let mut dom = VirtualDom::new_with_props(
        InitialDiffFiles,
        InitialDiffFilesProps {
            probe: Rc::clone(&probe),
        },
    );
    dom.provide_root_context(HostBinding(requests));
    let initial = dom.rebuild_to_vec();
    let scroll_node = initial
        .edits
        .iter()
        .find_map(|edit| match edit {
            Mutation::NewEventListener { name, id } if name == "scroll" => Some(*id),
            _ => None,
        })
        .unwrap();
    let mut viewport = probe.borrow().unwrap();
    dom.runtime().in_scope(ScopeId::ROOT, || {
        viewport.set(DiffScrollFixture::folding_viewport())
    });
    dom.render_immediate_to_vec();
    let data = EventData::Scroll(SerializedScrollData {
        scroll_top: 20_500.0,
        scroll_left: 0.0,
        scroll_width: 1_000,
        scroll_height: 40_084,
        client_width: 1_000,
        client_height: 800,
    });
    dom.runtime()
        .handle_event("scroll", Event::new(data.into_any(), false), scroll_node);
    dom.render_immediate_to_vec();
    assert!(dom_contains_text(&dom, "source-row-1000"));

    let mut grown = DiffScrollFixture::folding_viewport().unwrap();
    let extra = grown.lines[1..501].to_vec();
    grown.lines.splice(1..1, extra);
    grown.revision = 2;
    grown.total_lines += 500;
    dom.runtime()
        .in_scope(ScopeId::ROOT, || viewport.set(Some(grown)));
    dom.render_immediate_to_vec();

    assert!(dom_contains_text(&dom, "source-row-1000"));
}

fn dom_contains_text(dom: &VirtualDom, target: &str) -> bool {
    let Some(scope) = dom.get_scope(ScopeId::ROOT) else {
        return false;
    };
    vnode_contains_text(dom, scope.root_node(), target)
}

fn vnode_contains_text(dom: &VirtualDom, node: &dioxus::core::VNode, target: &str) -> bool {
    for root in node.template.roots {
        if template_node_contains_text(root, target) {
            return true;
        }
    }
    for (index, dynamic) in node.dynamic_nodes.iter().enumerate() {
        let matched = match dynamic {
            dioxus::core::DynamicNode::Text(text) => text.value.contains(target),
            dioxus::core::DynamicNode::Component(component) => component
                .mounted_scope(index, node, dom)
                .is_some_and(|scope| vnode_contains_text(dom, scope.root_node(), target)),
            dioxus::core::DynamicNode::Fragment(children) => children
                .iter()
                .any(|child| vnode_contains_text(dom, child, target)),
            dioxus::core::DynamicNode::Placeholder(_) => false,
        };
        if matched {
            return true;
        }
    }
    false
}

fn template_node_contains_text(node: &dioxus::core::TemplateNode, target: &str) -> bool {
    match node {
        dioxus::core::TemplateNode::Text { text } => text.contains(target),
        dioxus::core::TemplateNode::Element { children, .. } => children
            .iter()
            .any(|child| template_node_contains_text(child, target)),
        _ => false,
    }
}

#[test]
fn scrolling_to_a_pending_file_requests_that_file_without_navigation() {
    dioxus::html::set_event_converter(Box::new(dioxus::html::SerializedHtmlEventConverter));
    let requests = Rc::new(ReadRequests::default());
    let probe = Rc::new(RefCell::new(None));
    let mut dom = VirtualDom::new_with_props(
        InitialDiffFiles,
        InitialDiffFilesProps {
            probe: probe.clone(),
        },
    );
    dom.provide_root_context(HostBinding(requests.clone()));
    let initial = dom.rebuild_to_vec();
    let scroll_node = initial
        .edits
        .iter()
        .find_map(|edit| match edit {
            Mutation::NewEventListener { name, id } if name == "scroll" => Some(*id),
            _ => None,
        })
        .unwrap();
    let mut incoming = DiffScrollFixture::folding_viewport().unwrap();
    incoming.lines.truncate(1_001);
    incoming.total_lines = 1_001;
    incoming.has_more = true;
    let mut viewport = probe.borrow().unwrap();
    dom.runtime()
        .in_scope(ScopeId::ROOT, || viewport.set(Some(incoming)));
    dom.render_immediate_to_vec();
    requests.0.borrow_mut().clear();

    let data = EventData::Scroll(SerializedScrollData {
        scroll_top: 20_048.0,
        scroll_left: 0.0,
        scroll_width: 1_000,
        scroll_height: 21_000,
        client_width: 1_000,
        client_height: 800,
    });
    dom.runtime()
        .handle_event("scroll", Event::new(data.into_any(), false), scroll_node);
    dom.render_immediate_to_vec();

    let sent = requests.0.borrow();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].0, GitDiffSeekRequest::id());
    let vmux_ui::transport::HostPayload(request) =
        vmux_ui::transport::HostPayload::<GitDiffSeekRequest>::try_from(sent[0].1.as_slice())
            .unwrap();
    assert_eq!(request.path, "second.rs");
    assert_eq!((request.generation, request.revision), (1, 1));
}
