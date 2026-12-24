#![allow(non_snake_case)]

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

use dioxus::prelude::*;
use vmux_ui::components::error_state::ErrorState;
use vmux_ui::hooks::send;
use vmux_ui::i18n::translate;
use vmux_ui::scroll::{ScrollIntoView, ScrollPreload, Target};

use crate::event::{GitDiffRetryRequest, GitDiffRow, GitDiffViewport};

use geometry::{DiffGeometryCache, ScrollAnchor};
use layout::{DiffLayoutCache, DiffLayoutRevision};
use layout_update::{DiffDerived, DiffDerivedCache, ViewedFiles};
use section::{DiffLoadingSurface, DiffSection, DiffVirtualSpacer};
use section_body::{DiffNextRequest, DiffNextRequestKey, DiffRenderWindow, VisibleDiffLayout};
pub use section_header::GitFooter;
pub(super) use section_header::ListPager;

mod diff_comments;
mod geometry;
mod layout;
mod layout_update;
mod section;
mod section_body;
mod section_header;

#[derive(Clone)]
pub(super) struct DiffViewState {
    collapsed_files: Signal<HashSet<String>>,
    viewed_files: Signal<ViewedFiles>,
    scroll_container: Signal<Option<Rc<MountedData>>>,
    render_window: Signal<DiffRenderWindow>,
    revealed_file: Signal<String>,
    active_file: Signal<String>,
    next_request: Rc<DiffNextRequest>,
    derived_cache: Rc<RefCell<DiffDerivedCache>>,
    layout_cache: Rc<RefCell<DiffLayoutCache>>,
    geometry_cache: Rc<RefCell<DiffGeometryCache>>,
    scroll_position: Rc<Cell<f64>>,
    viewport_height: Rc<Cell<f64>>,
    geometry_window: Rc<Cell<Option<DiffRenderWindow>>>,
    pending_anchor: Rc<RefCell<Option<ScrollAnchor>>>,
}

impl PartialEq for DiffViewState {
    fn eq(&self, other: &Self) -> bool {
        self.collapsed_files == other.collapsed_files
            && self.viewed_files == other.viewed_files
            && Rc::ptr_eq(&self.layout_cache, &other.layout_cache)
    }
}

impl DiffViewState {
    fn use_state() -> Self {
        Self {
            collapsed_files: use_signal(HashSet::<String>::new),
            viewed_files: use_signal(ViewedFiles::default),
            scroll_container: use_signal(|| None::<Rc<MountedData>>),
            render_window: use_signal(DiffRenderWindow::default),
            revealed_file: use_signal(String::new),
            active_file: use_signal(String::new),
            next_request: use_hook(|| Rc::new(DiffNextRequest::default())),
            derived_cache: use_hook(|| Rc::new(RefCell::new(DiffDerivedCache::default()))),
            layout_cache: use_hook(|| Rc::new(RefCell::new(DiffLayoutCache::default()))),
            geometry_cache: use_hook(|| Rc::new(RefCell::new(DiffGeometryCache::default()))),
            scroll_position: use_hook(|| Rc::new(Cell::new(0.0))),
            viewport_height: use_hook(|| Rc::new(Cell::new(0.0))),
            geometry_window: use_hook(|| Rc::new(Cell::new(None::<DiffRenderWindow>))),
            pending_anchor: use_hook(|| Rc::new(RefCell::new(None::<ScrollAnchor>))),
        }
    }

    fn use_derived(
        &self,
        viewport: ReadSignal<Option<GitDiffViewport>>,
        rows_from: ReadSignal<Option<u32>>,
    ) -> Memo<DiffDerived> {
        let derived_cache = Rc::clone(&self.derived_cache);
        use_memo(move || {
            let viewport = viewport.read();
            let mut cache = derived_cache.borrow_mut();
            cache.update(viewport.as_ref(), *rows_from.read())
        })
    }

    fn use_layout_revision(
        &self,
        derived: Memo<DiffDerived>,
        viewport: ReadSignal<Option<GitDiffViewport>>,
        display_rows: ReadSignal<Vec<GitDiffRow>>,
        rows_from: ReadSignal<Option<u32>>,
        path: ReadSignal<String>,
        expected_paths: Vec<String>,
        identity: String,
    ) -> Memo<DiffLayoutRevision> {
        let derived_cache = Rc::clone(&self.derived_cache);
        let layout_cache = Rc::clone(&self.layout_cache);
        let geometry_cache = Rc::clone(&self.geometry_cache);
        let scroll_position = Rc::clone(&self.scroll_position);
        let pending_anchor = Rc::clone(&self.pending_anchor);
        use_memo(use_reactive!(|(expected_paths, identity)| {
            derived.read();
            let viewport = viewport.read();
            let rows = display_rows.read();
            let derived = derived_cache.borrow();
            let anchor = {
                let layout = layout_cache.borrow();
                let geometry = geometry_cache.borrow();
                if layout.has_viewport
                    && viewport
                        .as_ref()
                        .is_some_and(|viewport| viewport.generation == layout.generation)
                    && geometry.identity == *identity
                {
                    ScrollAnchor::capture(&layout.layout, &geometry.geometry, scroll_position.get())
                } else {
                    None
                }
            };
            let mut layout = layout_cache.borrow_mut();
            let previous = layout.version;
            let revision = layout.update(
                viewport.as_ref(),
                &rows,
                &expected_paths,
                &derived.fingerprints,
                *rows_from.read(),
                !path.read().is_empty(),
            );
            if revision.version != previous {
                *pending_anchor.borrow_mut() = anchor;
            }
            revision
        }))
    }

    fn use_geometry_revision(
        &self,
        layout_revision: Memo<DiffLayoutRevision>,
        identity: String,
    ) -> Memo<u64> {
        let layout_cache = Rc::clone(&self.layout_cache);
        let geometry_cache = Rc::clone(&self.geometry_cache);
        let scroll_position = Rc::clone(&self.scroll_position);
        let pending_anchor = Rc::clone(&self.pending_anchor);
        let geometry_window = Rc::clone(&self.geometry_window);
        let collapsed_files = self.collapsed_files;
        let render_window = self.render_window;
        use_memo(use_reactive!(|(identity,)| {
            layout_revision.read();
            let layout = layout_cache.borrow();
            let mut geometry = geometry_cache.borrow_mut();
            let same_document = geometry.identity == *identity;
            let revision = geometry.update(&layout, &identity, &collapsed_files.read());
            if !same_document {
                geometry_window.set(None);
            }
            if let Some(anchor) = pending_anchor.borrow_mut().take()
                && same_document
                && let Some(top) = anchor.restore(&layout.layout, &geometry.geometry)
            {
                scroll_position.set(top);
                geometry_window.set(Some(DiffRenderWindow::at(top, render_window.peek().height)));
            }
            revision
        }))
    }

    fn use_reveal_effect(
        &self,
        layout_revision: Memo<DiffLayoutRevision>,
        geometry_revision: Memo<u64>,
        reveal_path: Option<ReadSignal<Target>>,
        identity: String,
    ) {
        let layout_cache = Rc::clone(&self.layout_cache);
        let geometry_cache = Rc::clone(&self.geometry_cache);
        let mut revealed_file = self.revealed_file;
        let mut render_window = self.render_window;
        use_effect(use_reactive!(|(identity,)| {
            layout_revision.read();
            geometry_revision.read();
            let Some(reveal_path) = reveal_path else {
                return;
            };
            let request = reveal_path();
            let path = request.target;
            if path.is_empty() {
                return;
            }
            let key = format!("{identity}\0{}\0{path}", request.revision);
            if *revealed_file.peek() == key {
                return;
            }
            let layout = layout_cache.borrow();
            let geometry = geometry_cache.borrow();
            let Some(offset) = geometry.geometry.file_offset(&layout.layout, &path) else {
                return;
            };
            revealed_file.set(key);
            if request.behavior == ScrollBehavior::Smooth {
                ScrollIntoView::element_to_smooth("git-diff-viewport", offset);
            } else {
                let height = render_window.peek().height;
                render_window.set(DiffRenderWindow::at(offset, height));
                ScrollIntoView::element_to("git-diff-viewport", offset);
            }
        }));
    }

    fn use_viewed_effect(
        &self,
        layout_revision: Memo<DiffLayoutRevision>,
        onviewedchange: Option<EventHandler<usize>>,
        identity: String,
    ) {
        let layout_cache = Rc::clone(&self.layout_cache);
        let mut viewed_files = self.viewed_files;
        let mut collapsed_files = self.collapsed_files;
        use_effect(use_reactive!(|(identity,)| {
            layout_revision.read();
            let layout = layout_cache.borrow();
            let mut viewed = viewed_files.write();
            let mut collapsed = collapsed_files.write();
            viewed.reconcile(&identity, &layout.layout, &mut collapsed);
            if let Some(handler) = onviewedchange {
                handler.call(viewed.count(&identity, layout.layout.file_paths()));
            }
        }));
    }

    fn use_prefetch_effect(
        &self,
        layout_revision: Memo<DiffLayoutRevision>,
        geometry_revision: Memo<u64>,
        viewport: ReadSignal<Option<GitDiffViewport>>,
        loading: bool,
    ) {
        let next_request = Rc::clone(&self.next_request);
        let layout_cache = Rc::clone(&self.layout_cache);
        let geometry_cache = Rc::clone(&self.geometry_cache);
        let scroll_position = Rc::clone(&self.scroll_position);
        let viewport_height = Rc::clone(&self.viewport_height);
        let scroll_container = self.scroll_container;
        use_effect(move || {
            layout_revision.read();
            geometry_revision.read();
            let viewport = viewport.read();
            let has_more = viewport.as_ref().is_some_and(|viewport| viewport.has_more);
            let next_request_key = viewport.as_ref().map(DiffNextRequestKey::from);
            let row_count = viewport
                .as_ref()
                .map(|viewport| viewport.lines.len())
                .unwrap_or_default();
            let next_request = Rc::clone(&next_request);
            let placeholder = {
                let layout = layout_cache.borrow();
                let geometry = geometry_cache.borrow();
                layout.layout.placeholder_path(
                    &geometry.geometry,
                    DiffRenderWindow {
                        top: scroll_position.get(),
                        height: viewport_height.get(),
                    },
                )
            };
            if let Some(path) = placeholder
                && next_request_key.is_some()
            {
                next_request.send_seek(next_request_key, path);
                return;
            }
            if loading || !has_more || row_count == 0 {
                return;
            }
            spawn(async move {
                let Some(container) = scroll_container.peek().clone() else {
                    return;
                };
                let Ok(size) = container.get_scroll_size().await else {
                    return;
                };
                let Ok(rect) = container.get_client_rect().await else {
                    return;
                };
                if size.height <= rect.size.height * 4.0 {
                    next_request.send_key(next_request_key);
                }
            });
        });
    }

    fn handle_mounted(&self, event: Event<MountedData>) {
        self.scroll_position.set(0.0);
        self.geometry_window.set(None);
        let element = event.data();
        let mut scroll_container = self.scroll_container;
        scroll_container.set(Some(element.clone()));
        let position = Rc::clone(&self.scroll_position);
        let height = Rc::clone(&self.viewport_height);
        let mut render_window = self.render_window;
        spawn(async move {
            let Ok(rect) = element.get_client_rect().await else {
                return;
            };
            let top = element
                .get_scroll_offset()
                .await
                .map(|offset| offset.y)
                .unwrap_or_default();
            position.set(top);
            height.set(rect.size.height);
            render_window.set(DiffRenderWindow::at(top, rect.size.height));
        });
    }

    fn handle_scroll(
        &self,
        event: Event<ScrollData>,
        next_request_key: Option<DiffNextRequestKey>,
        has_more: bool,
        loading: bool,
        onactivefile: Option<EventHandler<String>>,
    ) {
        self.scroll_position.set(event.scroll_top());
        self.viewport_height.set(f64::from(event.client_height()));
        let had_geometry_window = self.geometry_window.replace(None).is_some();
        let viewport_window =
            DiffRenderWindow::from_scroll(event.scroll_top(), f64::from(event.client_height()));
        let current_window = *self.render_window.peek();
        if had_geometry_window
            || !current_window.covers(event.scroll_top(), f64::from(event.client_height()))
                && current_window != viewport_window
        {
            let mut render_window = self.render_window;
            render_window.set(viewport_window);
        }
        let layout = self.layout_cache.borrow();
        let geometry = self.geometry_cache.borrow();
        let placeholder = layout.layout.placeholder_path(
            &geometry.geometry,
            DiffRenderWindow {
                top: event.scroll_top(),
                height: f64::from(event.client_height()),
            },
        );
        let mut active_file = self.active_file;
        if let Some(path) = geometry
            .geometry
            .file_at(&layout.layout, event.scroll_top() + 1.0)
            && *active_file.peek() != path
        {
            active_file.set(path.clone());
            if let Some(handler) = onactivefile {
                handler.call(path);
            }
        }
        if let Some(path) = placeholder {
            self.next_request.send_seek(next_request_key, path);
        } else if has_more && !loading && ScrollPreload::DOCUMENT.reached(&event) {
            self.next_request.send_key(next_request_key);
        }
    }

    fn visible_layout(
        &self,
        identity: &str,
        collapsed: &HashSet<String>,
        initial_loading: bool,
    ) -> VisibleDiffLayout {
        if initial_loading {
            return VisibleDiffLayout {
                top_spacer: 0.0,
                bottom_spacer: 0.0,
                sections: Vec::new(),
            };
        }
        let layout = self.layout_cache.borrow();
        let geometry = self.geometry_cache.borrow();
        layout.layout.visible(
            identity,
            collapsed,
            &geometry.geometry,
            self.geometry_window
                .get()
                .unwrap_or(*self.render_window.read()),
            true,
        )
    }
}

#[component]
pub fn DiffView(
    repo_root: ReadSignal<String>,
    path: ReadSignal<String>,
    #[props(default)] path_bytes: Vec<u8>,
    #[props(default)] identity: String,
    #[props(default)] reveal_path: Option<ReadSignal<Target>>,
    #[props(default)] onactivefile: Option<EventHandler<String>>,
    #[props(default)] onviewedchange: Option<EventHandler<usize>>,
    #[props(default)] expected_paths: Vec<String>,
    viewport: ReadSignal<Option<GitDiffViewport>>,
    display_rows: ReadSignal<Vec<GitDiffRow>>,
    rows_from: ReadSignal<Option<u32>>,
    loading: bool,
    visible: bool,
) -> Element {
    let state = DiffViewState::use_state();
    let expected_path_count = expected_paths.len();
    let derived = state.use_derived(viewport, rows_from);
    let layout_revision = state.use_layout_revision(
        derived,
        viewport,
        display_rows,
        rows_from,
        path,
        expected_paths,
        identity.clone(),
    );
    let geometry_revision = state.use_geometry_revision(layout_revision, identity.clone());
    state.use_reveal_effect(
        layout_revision,
        geometry_revision,
        reveal_path,
        identity.clone(),
    );
    state.use_viewed_effect(layout_revision, onviewedchange, identity.clone());
    state.use_prefetch_effect(layout_revision, geometry_revision, viewport, loading);

    let viewport_state = viewport.read();
    let vp = viewport_state.as_ref();
    let rows = vp.map_or(&[][..], |vp| vp.lines.as_slice());
    let error = vp.map_or("", |vp| vp.error.as_str());
    let has_more = vp.is_some_and(|vp| vp.has_more);
    let (generation, revision) = vp.map_or((0, 0), |vp| (vp.generation, vp.revision));
    let next_request_key = vp.map(DiffNextRequestKey::from);
    let gw = derived.read().gutter_width;
    let total_rows = u32::try_from(rows.len()).unwrap_or(u32::MAX);
    let collapsed_snapshot = (state.collapsed_files)();
    layout_revision.read();
    geometry_revision.read();
    let initial_loading = loading && vp.is_none() && expected_path_count == 0;
    let VisibleDiffLayout {
        top_spacer,
        bottom_spacer,
        sections,
    } = state.visible_layout(&identity, &collapsed_snapshot, initial_loading);
    let mount_state = state.clone();
    let scroll_state = state.clone();
    rsx! {
        div {
            key: "{identity}",
            id: "git-diff-viewport",
            "data-vmux-preserve-scroll": "",
            onmounted: move |event: Event<MountedData>| mount_state.handle_mounted(event),
            class: if visible { "min-h-0 flex-1 overflow-auto bg-transparent font-mono text-[11px] leading-5" } else { "hidden" },
            style: "overflow-anchor:none;scrollbar-gutter:stable;",
            onscroll: move |event| scroll_state.handle_scroll(event, next_request_key, has_more, loading, onactivefile),
            if initial_loading {
                DiffLoadingSurface { height: state.render_window.read().height.max(360.0) }
            } else if !error.is_empty() {
                ErrorState {
                    class: "min-h-64 font-sans".to_string(),
                    message: error.to_string(),
                    on_retry: move |_| {
                        let _ = send(&GitDiffRetryRequest);
                    },
                }
            } else if rows.is_empty() && expected_path_count == 0 {
                div { class: "p-3 text-xs text-muted-foreground", {translate("git-no-changes")} }
            }
            if top_spacer > 0.0 {
                DiffVirtualSpacer { height: top_spacer }
            }
            for section in sections {
                DiffSection {
                    key: "section-{section.index}-{section.file_path:?}",
                    state: state.clone(),
                    section,
                    identity: identity.clone(),
                    repo_root,
                    path,
                    path_bytes: path_bytes.clone(),
                    rows: rows.to_vec(),
                    generation,
                    revision,
                    total_rows,
                    gutter_width: gw,
                    onviewedchange,
                }
            }
            if bottom_spacer > 0.0 {
                DiffVirtualSpacer { height: bottom_spacer }
            }
        }
    }
}

#[cfg(test)]
mod tests;
