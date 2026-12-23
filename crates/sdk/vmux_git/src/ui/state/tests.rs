use super::*;
use crate::event::{DiffKind, DiffLine, GitDiffRow, GitDiffViewport};
use crate::state::{GitDiffAppend, GitPageControllerState, GitPageSnapshot, GitUiState};
use std::{
    cell::RefCell,
    future::Future,
    rc::Rc,
    task::{Context, Waker},
};
use vmux_api::BinEvent;
use vmux_ui::hooks::EventListenerError;
use vmux_ui::transport::{BytesListener, HostScope, PageHost};

#[derive(Default)]
struct PreviewHost(RefCell<Vec<BytesListener>>);

impl PageHost for PreviewHost {
    fn send(&self, _: &str, _: &[u8]) -> Result<(), EventListenerError> {
        Ok(())
    }

    fn listen(&self, id: &str, listener: BytesListener) -> Result<(), EventListenerError> {
        if id == GitUiState::id() {
            self.0.borrow_mut().push(listener);
        }
        Ok(())
    }
}

struct DiffPreview {
    host: Rc<PreviewHost>,
    dom: VirtualDom,
    _scope: HostScope,
}

impl DiffPreview {
    fn new() -> Self {
        let host = Rc::new(PreviewHost::default());
        let scope = HostScope::enter(host.clone());
        let mut dom = VirtualDom::new(CachedDiffPreview);
        dom.provide_root_context(vmux_ui::transport::HostBinding(host.clone()));
        dom.rebuild_to_vec();
        let mut preview = Self {
            host,
            dom,
            _scope: scope,
        };
        preview.render();
        preview
    }

    fn publish(&mut self, state: GitUiState) -> String {
        let frame =
            vmux_api::UiStateFrame::<GitUiState, crate::state::GitUiStatePatch>::Snapshot(state);
        self.receive(frame);
        self.render()
    }

    fn receive(
        &mut self,
        frame: vmux_api::UiStateFrame<GitUiState, crate::state::GitUiStatePatch>,
    ) {
        let bytes = rkyv::to_bytes::<rkyv::rancor::Error>(&frame).unwrap();
        for listener in self.host.0.borrow_mut().iter_mut() {
            listener(&bytes);
        }
    }

    fn render(&mut self) -> String {
        for _ in 0..4 {
            let mut context = Context::from_waker(Waker::noop());
            let _ = std::pin::pin!(self.dom.wait_for_work()).poll(&mut context);
            self.dom.render_immediate_to_vec();
        }
        collect_dom_text(&self.dom)
    }
}

fn collect_dom_text(dom: &VirtualDom) -> String {
    let mut out = String::new();
    if let Some(scope) = dom.get_scope(ScopeId::ROOT) {
        visit_dom_vnode(dom, scope.root_node(), &mut out);
    }
    out
}

fn visit_dom_vnode(dom: &VirtualDom, node: &dioxus::core::VNode, out: &mut String) {
    for root in node.template.roots {
        visit_template_node(root, out);
    }
    for attrs in &node.dynamic_attrs {
        for attr in attrs.iter() {
            match &attr.value {
                dioxus::core::AttributeValue::Text(value) => {
                    let _ = std::fmt::Write::write_fmt(out, format_args!(" {}={value}", attr.name));
                }
                dioxus::core::AttributeValue::Int(value) => {
                    let _ = std::fmt::Write::write_fmt(out, format_args!(" {}={value}", attr.name));
                }
                dioxus::core::AttributeValue::Float(value) => {
                    let _ = std::fmt::Write::write_fmt(out, format_args!(" {}={value}", attr.name));
                }
                dioxus::core::AttributeValue::Bool(value) => {
                    let _ = std::fmt::Write::write_fmt(out, format_args!(" {}={value}", attr.name));
                }
                _ => {}
            }
        }
    }
    for (index, dynamic) in node.dynamic_nodes.iter().enumerate() {
        match dynamic {
            dioxus::core::DynamicNode::Text(text) => out.push_str(&text.value),
            dioxus::core::DynamicNode::Component(component) => {
                if let Some(scope) = component.mounted_scope(index, node, dom) {
                    visit_dom_vnode(dom, scope.root_node(), out);
                }
            }
            dioxus::core::DynamicNode::Fragment(children) => {
                for child in children {
                    visit_dom_vnode(dom, child, out);
                }
            }
            dioxus::core::DynamicNode::Placeholder(_) => {}
        }
    }
}

fn visit_template_node(node: &dioxus::core::TemplateNode, out: &mut String) {
    match node {
        dioxus::core::TemplateNode::Text { text } => out.push_str(text),
        dioxus::core::TemplateNode::Element { children, .. } => {
            for child in *children {
                visit_template_node(child, out);
            }
        }
        _ => {}
    }
}

#[component]
fn CachedDiffPreview() -> Element {
    vmux_ui::hooks::use_ui_state::<GitUiState>();
    vmux_ui::hooks::use_ui_state::<vmux_api::page_location::PageLocationUiState>();
    let state = GitPageState::use_state();
    let viewport = (state.diff.viewport)();
    let rows = (state.diff.rows)();
    rsx! { div {
        "data-revision": viewport.as_ref().map(|viewport| viewport.revision).unwrap_or_default(),
        "data-lines": viewport.as_ref().map(|viewport| viewport.lines.len()).unwrap_or_default(),
        if viewport.is_some() && !rows.is_empty() { "populated diff" } else { "empty diff" }
    } }
}

#[test]
fn diff_chunks_survive_other_updates_before_the_next_document_frame() {
    let mut preview = DiffPreview::new();
    let controller = GitPageControllerState {
        focused_panel: crate::state::GitPanel::Branches,
        selected_branch: "feature".to_string(),
        ..Default::default()
    };
    preview.publish(GitUiState {
        snapshot: GitPageSnapshot {
            workspace: "/repo".to_string(),
            diff_viewport: Some(GitDiffViewport {
                generation: 1,
                revision: 1,
                first_line: 0,
                total_lines: 3,
                has_more: true,
                lines: vec![line(1)],
                markers: Vec::new(),
                error: String::new(),
            }),
            diff_rows: vec![GitDiffRow::Line(0)],
            ..Default::default()
        },
        controller: controller.clone(),
        ..Default::default()
    });
    for revision in 2..=3 {
        preview.receive(vmux_api::UiStateFrame::Updates(vec![
            GitDiffAppend {
                viewport: GitDiffViewport {
                    generation: 1,
                    revision,
                    first_line: revision as u32 - 1,
                    total_lines: 3,
                    has_more: revision < 3,
                    lines: vec![line(revision as u32)],
                    markers: Vec::new(),
                    error: String::new(),
                },
                rows_from: revision as u32 - 1,
                rows: vec![GitDiffRow::Line(revision as u32 - 1)],
            }
            .into(),
        ]));
    }
    preview.receive(vmux_api::UiStateFrame::Updates(vec![controller.into()]));

    let rendered = preview.render();
    assert!(rendered.contains("data-revision=3"), "{rendered}");
    assert!(rendered.contains("data-lines=3"), "{rendered}");
}

#[test]
fn a_loaded_diff_is_present_in_the_first_recovered_document_frame() {
    let host = Rc::new(PreviewHost::default());
    let _host = HostScope::enter(host.clone());
    let mut page = vmux_page::PageDom::mount(CachedDiffPreview, vmux_page::Instance::default());
    page.rebuild();
    for _ in 0..4 {
        page.flushed();
        let _ = page.render();
    }
    let state = GitUiState {
        snapshot: GitPageSnapshot {
            workspace: "/repo".to_string(),
            diff_viewport: Some(GitDiffViewport {
                generation: 1,
                revision: 1,
                first_line: 0,
                total_lines: 1,
                has_more: false,
                lines: vec![line(1)],
                markers: Vec::new(),
                error: String::new(),
            }),
            diff_rows: vec![GitDiffRow::Line(0)],
            ..Default::default()
        },
        ..Default::default()
    };
    let frame =
        vmux_api::UiStateFrame::<GitUiState, crate::state::GitUiStatePatch>::Snapshot(state);
    let bytes = rkyv::to_bytes::<rkyv::rancor::Error>(&frame).unwrap();
    for listener in host.0.borrow_mut().iter_mut() {
        listener(&bytes);
    }
    for _ in 0..4 {
        page.flushed();
        let _ = page.render();
    }
    let recovered = page.rebuild();
    let recovered = String::from_utf8_lossy(&recovered);
    assert!(recovered.contains("populated diff"));
    assert!(!recovered.contains("empty diff"));
}

#[test]
fn host_diff_snapshots_control_whether_the_mounted_diff_stays_visible_or_clears() {
    let mut preview = DiffPreview::new();
    let loaded = GitUiState {
        snapshot: GitPageSnapshot {
            workspace: "/repo".to_string(),
            diff_viewport: Some(GitDiffViewport {
                generation: 1,
                revision: 1,
                first_line: 0,
                total_lines: 1,
                has_more: false,
                lines: vec![line(1)],
                markers: Vec::new(),
                error: String::new(),
            }),
            diff_rows: vec![GitDiffRow::Line(0)],
            ..Default::default()
        },
        controller: GitPageControllerState {
            focused_panel: crate::state::GitPanel::Branches,
            selected_branch: "feature".to_string(),
            ..Default::default()
        },
        ..Default::default()
    };
    assert!(preview.publish(loaded.clone()).contains("populated diff"));
    let mut refreshing = loaded.clone();
    refreshing.snapshot.diff_loading = true;
    refreshing.controller.selected_branch_path = "second.rs".to_string();
    refreshing.controller.selected_branch_path_bytes = b"second.rs".to_vec();
    assert!(preview.publish(refreshing).contains("populated diff"));
    let mut cleared = loaded.clone();
    cleared.snapshot.diff_viewport = None;
    cleared.snapshot.diff_rows.clear();
    cleared.snapshot.diff_loading = true;
    cleared.controller.selected_branch = "main".to_string();
    assert!(preview.publish(cleared).contains("empty diff"));
    let mut incoming = loaded;
    incoming.controller.selected_branch = "main".to_string();
    assert!(preview.publish(incoming).contains("populated diff"));
}

fn line(number: u32) -> DiffLine {
    DiffLine {
        kind: DiffKind::Context,
        old_no: Some(number),
        new_no: Some(number),
        hunk: None,
        spans: Vec::new(),
    }
}

fn append(generation: u64, revision: u64) -> GitDiffAppend {
    GitDiffAppend {
        viewport: GitDiffViewport {
            generation,
            revision,
            first_line: 0,
            total_lines: 0,
            has_more: false,
            lines: Vec::new(),
            markers: Vec::new(),
            error: String::new(),
        },
        rows_from: 0,
        rows: Vec::new(),
    }
}

#[test]
fn diff_update_cursor_processes_only_unseen_updates() {
    let mut cursor = DiffUpdateCursor::default();
    let mut updates = vec![append(3, 1), append(3, 2)];

    assert_eq!(cursor.start(&updates), 0);
    cursor.capture(&updates);
    assert_eq!(cursor.start(&updates), 2);

    updates.push(append(3, 3));
    assert_eq!(cursor.start(&updates), 2);

    let replaced = vec![append(4, 1), append(4, 2)];
    assert_eq!(cursor.start(&replaced), 0);
}

#[test]
fn diff_updates_append_without_replacing_the_loaded_buffer() {
    let mut viewport = Some(GitDiffViewport {
        generation: 7,
        revision: 1,
        first_line: 0,
        total_lines: 4,
        has_more: true,
        lines: vec![line(1), line(2)],
        markers: Vec::new(),
        error: String::new(),
    });
    let mut rows = vec![GitDiffRow::Line(0), GitDiffRow::Line(1)];
    let update = GitDiffAppend {
        viewport: GitDiffViewport {
            generation: 7,
            revision: 2,
            first_line: 2,
            total_lines: 4,
            has_more: false,
            lines: vec![line(3), line(4)],
            markers: Vec::new(),
            error: String::new(),
        },
        rows_from: 1,
        rows: vec![
            GitDiffRow::Line(1),
            GitDiffRow::Line(2),
            GitDiffRow::Line(3),
        ],
    };

    assert_eq!(
        GitDiffState::append_to(&mut viewport, &mut rows, &update),
        Some(1)
    );
    let viewport = viewport.unwrap();
    assert_eq!(viewport.lines.len(), 4);
    assert_eq!(viewport.revision, 2);
    assert_eq!(
        rows,
        [
            GitDiffRow::Line(0),
            GitDiffRow::Line(1),
            GitDiffRow::Line(2),
            GitDiffRow::Line(3)
        ]
    );
}

#[test]
fn stale_diff_updates_are_ignored() {
    let mut viewport = Some(GitDiffViewport {
        generation: 8,
        revision: 1,
        first_line: 0,
        total_lines: 2,
        has_more: false,
        lines: vec![line(1)],
        markers: Vec::new(),
        error: String::new(),
    });
    let mut rows = vec![GitDiffRow::Line(0)];
    let update = GitDiffAppend {
        viewport: GitDiffViewport {
            generation: 7,
            revision: 2,
            first_line: 1,
            total_lines: 2,
            has_more: false,
            lines: vec![line(2)],
            markers: Vec::new(),
            error: String::new(),
        },
        rows_from: 0,
        rows: vec![GitDiffRow::Line(1)],
    };

    assert_eq!(
        GitDiffState::append_to(&mut viewport, &mut rows, &update),
        None
    );
    assert_eq!(viewport.unwrap().lines.len(), 1);
    assert_eq!(rows, [GitDiffRow::Line(0)]);
}

#[test]
fn stale_diff_update_does_not_block_a_following_current_update() {
    let mut viewport = Some(GitDiffViewport {
        generation: 8,
        revision: 1,
        first_line: 0,
        total_lines: 3,
        has_more: true,
        lines: vec![line(1)],
        markers: Vec::new(),
        error: String::new(),
    });
    let mut rows = vec![GitDiffRow::Line(0)];
    let updates = [
        GitDiffAppend {
            viewport: GitDiffViewport {
                generation: 7,
                revision: 2,
                first_line: 1,
                total_lines: 2,
                has_more: false,
                lines: vec![line(2)],
                markers: Vec::new(),
                error: String::new(),
            },
            rows_from: 0,
            rows: vec![GitDiffRow::Line(1)],
        },
        GitDiffAppend {
            viewport: GitDiffViewport {
                generation: 8,
                revision: 2,
                first_line: 1,
                total_lines: 3,
                has_more: false,
                lines: vec![line(2), line(3)],
                markers: Vec::new(),
                error: String::new(),
            },
            rows_from: 0,
            rows: vec![
                GitDiffRow::Line(0),
                GitDiffRow::Line(1),
                GitDiffRow::Line(2),
            ],
        },
    ];

    assert_eq!(
        GitDiffState::append_all_to(&mut viewport, &mut rows, &updates),
        Some(0)
    );
    let viewport = viewport.unwrap();
    assert_eq!(viewport.lines.len(), 3);
    assert_eq!(viewport.revision, 2);
    assert_eq!(
        rows,
        [
            GitDiffRow::Line(0),
            GitDiffRow::Line(1),
            GitDiffRow::Line(2)
        ]
    );
}

#[test]
fn a_full_projection_replaces_rows_for_the_same_loaded_lines() {
    let viewport = GitDiffViewport {
        generation: 9,
        revision: 1,
        first_line: 0,
        total_lines: 2,
        has_more: false,
        lines: vec![line(1), line(2)],
        markers: Vec::new(),
        error: String::new(),
    };
    let snapshot = GitPageSnapshot {
        diff_viewport: Some(viewport.clone()),
        diff_rows: vec![GitDiffRow::Line(0), GitDiffRow::Line(1)],
        ..Default::default()
    };

    assert!(GitDiffState::replaces(
        Some(&viewport),
        &[GitDiffRow::Line(0)],
        &snapshot,
    ));
}

#[test]
fn a_full_projection_replaces_same_sized_stale_content() {
    let current = GitDiffViewport {
        generation: 9,
        revision: 1,
        first_line: 0,
        total_lines: 2,
        has_more: false,
        lines: vec![line(1), line(2)],
        markers: Vec::new(),
        error: String::new(),
    };
    let mut incoming = current.clone();
    incoming.revision = 2;
    incoming.has_more = true;
    incoming.lines[1] = line(3);
    let snapshot = GitPageSnapshot {
        diff_viewport: Some(incoming),
        diff_rows: vec![GitDiffRow::Line(0), GitDiffRow::Line(1)],
        ..Default::default()
    };

    assert!(GitDiffState::replaces(
        Some(&current),
        &[GitDiffRow::Line(0), GitDiffRow::Line(1)],
        &snapshot,
    ));
}

#[test]
fn an_older_base_projection_does_not_rewind_appended_diff() {
    let current = GitDiffViewport {
        generation: 9,
        revision: 3,
        first_line: 0,
        total_lines: 3,
        has_more: false,
        lines: vec![line(1), line(2), line(3)],
        markers: Vec::new(),
        error: String::new(),
    };
    let snapshot = GitPageSnapshot {
        diff_viewport: Some(GitDiffViewport {
            generation: 9,
            revision: 1,
            first_line: 0,
            total_lines: 3,
            has_more: true,
            lines: vec![line(1)],
            markers: Vec::new(),
            error: String::new(),
        }),
        diff_rows: vec![GitDiffRow::Line(0)],
        ..Default::default()
    };

    assert!(!GitDiffState::replaces(
        Some(&current),
        &[
            GitDiffRow::Line(0),
            GitDiffRow::Line(1),
            GitDiffRow::Line(2),
        ],
        &snapshot,
    ));
}
