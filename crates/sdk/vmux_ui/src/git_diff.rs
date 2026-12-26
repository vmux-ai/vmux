#![allow(non_snake_case)]

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

use dioxus::prelude::*;
use sha2::Digest;
use vmux_api::git::{GitDiffRetryRequest, GitDiffRow, GitDiffViewport};

use crate::components::error_state::ErrorState;
use crate::components::virtual_list::{
    VirtualList, VirtualListRow, VirtualRange, VirtualScrollAlign,
};
use crate::hooks::send;
use crate::i18n::translate;
use crate::scroll::{ScrollIntoView, ScrollPreload, Target};

use geometry::{DIFF_LINE_HEIGHT, DIFF_OVERSCAN, DiffVirtualModelCache, ScrollAnchor};
use layout::{DiffLayoutCache, DiffLayoutRevision};
use layout_update::{DiffDerived, DiffDerivedCache, ViewedFiles};
use section_body::{DiffNextRequest, DiffNextRequestKey, DiffVirtualItemView};
pub use section_header::GitFooter;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffAnchor(pub String);

impl From<&[u8]> for DiffAnchor {
    fn from(path: &[u8]) -> Self {
        Self(format!("diff-{:x}", sha2::Sha256::digest(path)))
    }
}

mod diff_comments;
mod geometry;
mod layout;
mod layout_update;
mod section;
mod section_body;
mod section_header;

#[derive(Clone, Default)]
struct DiffRangeContext {
    next_request_key: Option<DiffNextRequestKey>,
    has_more: bool,
    loading: bool,
    has_placeholders: bool,
    onactivefile: Option<EventHandler<String>>,
}

#[derive(Clone)]
pub(super) struct DiffViewState {
    collapsed_files: Signal<HashSet<String>>,
    viewed_files: Signal<ViewedFiles>,
    revealed_file: Signal<String>,
    active_file: Signal<String>,
    scroll_target: Signal<Option<usize>>,
    anchored_pins: Signal<Vec<usize>>,
    next_request: Rc<DiffNextRequest>,
    derived_cache: Rc<RefCell<DiffDerivedCache>>,
    layout_cache: Rc<RefCell<DiffLayoutCache>>,
    model_cache: Rc<RefCell<DiffVirtualModelCache>>,
    visible_range: Rc<Cell<VirtualRange>>,
    pending_anchor: Rc<RefCell<Option<ScrollAnchor>>>,
    range_context: Rc<RefCell<DiffRangeContext>>,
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
            revealed_file: use_signal(String::new),
            active_file: use_signal(String::new),
            scroll_target: use_signal(|| None::<usize>),
            anchored_pins: use_signal(Vec::<usize>::new),
            next_request: use_hook(|| Rc::new(DiffNextRequest::default())),
            derived_cache: use_hook(|| Rc::new(RefCell::new(DiffDerivedCache::default()))),
            layout_cache: use_hook(|| Rc::new(RefCell::new(DiffLayoutCache::default()))),
            model_cache: use_hook(|| Rc::new(RefCell::new(DiffVirtualModelCache::default()))),
            visible_range: use_hook(|| Rc::new(Cell::new(VirtualRange::default()))),
            pending_anchor: use_hook(|| Rc::new(RefCell::new(None::<ScrollAnchor>))),
            range_context: use_hook(|| Rc::new(RefCell::new(DiffRangeContext::default()))),
        }
    }

    fn toggle_viewed(
        &self,
        key: String,
        fingerprint: Option<layout_update::DiffFingerprint>,
        checked: bool,
        height_element: &str,
        identity: &str,
        onviewedchange: Option<EventHandler<usize>>,
    ) {
        crate::animation::Height::transition(height_element);
        let mut viewed_files = self.viewed_files;
        let mut collapsed_files = self.collapsed_files;
        let mut viewed = viewed_files.write();
        let mut collapsed = collapsed_files.write();
        viewed.toggle(key, fingerprint, checked, &mut collapsed);
        if let Some(handler) = onviewedchange {
            handler.call(viewed.count(identity, self.layout_cache.borrow().layout.file_paths()));
        }
    }

    fn toggle_collapsed(&self, key: &str, height_element: &str) {
        crate::animation::Height::transition(height_element);
        let mut collapsed_files = self.collapsed_files;
        let mut files = collapsed_files.write();
        if !files.remove(key) {
            files.insert(key.to_string());
        }
    }

    fn handle_range_change(&self, range: VirtualRange) {
        self.visible_range.set(range);
        if !self.anchored_pins.peek().is_empty()
            && self
                .scroll_target
                .peek()
                .is_some_and(|target| target >= range.start && target < range.end)
        {
            let mut anchored_pins = self.anchored_pins;
            anchored_pins.set(Vec::new());
        }
        let ctx = self.range_context.borrow().clone();
        let cache = self.model_cache.borrow();
        let mut active_file = self.active_file;
        if let Some(path) = cache.model.file_at_range(range)
            && *active_file.peek() != path
        {
            active_file.set(path.clone());
            if let Some(handler) = ctx.onactivefile {
                handler.call(path);
            }
        }
        if let Some(path) = cache.model.prioritized_placeholder(range) {
            self.next_request.send_seek(ctx.next_request_key, path);
        } else if ctx.has_more
            && !ctx.loading
            && range.end >= cache.model.items.len()
            && !cache.model.items.is_empty()
        {
            self.next_request.send_key(ctx.next_request_key);
        }
    }

    fn handle_load_more(&self) {
        let ctx = self.range_context.borrow().clone();
        if !ctx.has_placeholders {
            self.next_request.send_key(ctx.next_request_key);
        }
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
    let derived: Memo<DiffDerived> = {
        let derived_cache = Rc::clone(&state.derived_cache);
        use_memo(move || {
            let viewport = viewport.read();
            let mut cache = derived_cache.borrow_mut();
            cache.update(viewport.as_ref(), *rows_from.read())
        })
    };
    let layout_revision: Memo<DiffLayoutRevision> = {
        let derived_cache = Rc::clone(&state.derived_cache);
        let layout_cache = Rc::clone(&state.layout_cache);
        let model_cache = Rc::clone(&state.model_cache);
        let visible_range = Rc::clone(&state.visible_range);
        let pending_anchor = Rc::clone(&state.pending_anchor);
        let identity = identity.clone();
        use_memo(use_reactive!(|(expected_paths, identity)| {
            derived.read();
            let viewport = viewport.read();
            let rows = display_rows.read();
            let derived = derived_cache.borrow();
            let anchor = {
                let layout = layout_cache.borrow();
                let model = model_cache.borrow();
                if layout.has_viewport
                    && viewport
                        .as_ref()
                        .is_some_and(|viewport| viewport.generation == layout.generation)
                    && model.identity == *identity
                {
                    ScrollAnchor::capture(&model.model, visible_range.get())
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
    };
    let model_revision: Memo<u64> = {
        let layout_cache = Rc::clone(&state.layout_cache);
        let model_cache = Rc::clone(&state.model_cache);
        let pending_anchor = Rc::clone(&state.pending_anchor);
        let collapsed_files = state.collapsed_files;
        let mut scroll_target = state.scroll_target;
        let mut anchored_pins = state.anchored_pins;
        let identity = identity.clone();
        use_memo(use_reactive!(|(identity,)| {
            layout_revision.read();
            let layout = layout_cache.borrow();
            let mut cache = model_cache.borrow_mut();
            let same_document = cache.identity == *identity;
            let revision = cache.update(&layout, &identity, &collapsed_files.read());
            if !same_document {
                scroll_target.set(None);
                anchored_pins.set(Vec::new());
            }
            if let Some(anchor) = pending_anchor.borrow_mut().take()
                && same_document
                && let Some((target_index, pins)) = anchor.restore(&cache.model)
            {
                anchored_pins.set(pins);
                scroll_target.set(Some(target_index));
            }
            revision
        }))
    };
    {
        let model_cache = Rc::clone(&state.model_cache);
        let mut revealed_file = state.revealed_file;
        let mut scroll_target = state.scroll_target;
        let identity = identity.clone();
        use_effect(use_reactive!(|(identity,)| {
            layout_revision.read();
            model_revision.read();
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
            let cache = model_cache.borrow();
            let Some(header_index) = cache.model.file_header_index(&path) else {
                return;
            };
            let Some(offset) = cache.model.file_offset(&path) else {
                return;
            };
            revealed_file.set(key);
            if request.behavior == ScrollBehavior::Smooth {
                ScrollIntoView::element_to_smooth("git-diff-viewport", offset);
            } else {
                scroll_target.set(Some(header_index));
            }
        }));
    }
    {
        let layout_cache = Rc::clone(&state.layout_cache);
        let mut viewed_files = state.viewed_files;
        let mut collapsed_files = state.collapsed_files;
        let identity = identity.clone();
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

    let viewport_state = viewport.read();
    let vp = viewport_state.as_ref();
    let rows = vp.map_or(&[][..], |vp| vp.lines.as_slice());
    let error = vp.map_or("", |vp| vp.error.as_str());
    let has_more = vp.is_some_and(|vp| vp.has_more);
    let (generation, revision) = vp.map_or((0, 0), |vp| (vp.generation, vp.revision));
    let next_request_key = vp.map(DiffNextRequestKey::from);
    let gw = derived.read().gutter_width;
    let total_rows = u32::try_from(rows.len()).unwrap_or(u32::MAX);
    layout_revision.read();
    model_revision.read();
    let initial_loading = loading && vp.is_none() && expected_path_count == 0;
    let has_error = !error.is_empty();
    let (items, measured_heights, sticky_indices) = if initial_loading || has_error {
        (Vec::new(), Vec::new(), Vec::new())
    } else {
        let cache = state.model_cache.borrow();
        (
            cache.model.items.clone(),
            cache.model.measured_heights.clone(),
            cache.model.sticky_indices.clone(),
        )
    };
    let item_count = items.len();
    let pinned_indices = (state.anchored_pins)();
    let has_placeholders = state.model_cache.borrow().model.has_placeholder();
    *state.range_context.borrow_mut() = DiffRangeContext {
        next_request_key,
        has_more,
        loading,
        has_placeholders,
        onactivefile,
    };
    let empty = if has_error {
        Some(rsx! {
            ErrorState {
                class: "min-h-64 font-sans".to_string(),
                message: error.to_string(),
                on_retry: move |_| {
                    let _ = send(&GitDiffRetryRequest);
                },
            }
        })
    } else if !initial_loading && rows.is_empty() && expected_path_count == 0 {
        Some(rsx! {
            div { class: "p-3 text-xs text-muted-foreground", {translate("git-no-changes")} }
        })
    } else {
        None
    };
    let list_class = if visible {
        "min-h-0 flex-1 max-h-none! overflow-x-auto bg-transparent font-mono text-[11px] leading-5"
    } else {
        "hidden"
    };
    let range_state = state.clone();
    let load_more_state = state.clone();
    let render_state = state.clone();
    let render_rows = rows.to_vec();

    rsx! {
        VirtualList {
            key: "{identity}",
            id: "git-diff-viewport".to_string(),
            class: list_class.to_string(),
            item_count,
            item_height: DIFF_LINE_HEIGHT,
            viewport_height: 800.0,
            overscan: DIFF_OVERSCAN,
            measured_heights,
            sticky_indices,
            pinned_indices,
            scroll_to_index: (state.scroll_target)(),
            scroll_align: VirtualScrollAlign::Start,
            has_more: has_more && !initial_loading && !has_error,
            loading_more: initial_loading || (loading && has_more),
            skeleton_tail_count: if initial_loading { 6 } else { 3 },
            preload: Some(ScrollPreload::DOCUMENT),
            on_load_more: move |_| {
                load_more_state.handle_load_more();
            },
            on_range_change: move |range| {
                range_state.handle_range_change(range);
            },
            empty,
            render_row: move |vrow: VirtualListRow| {
                let Some(item) = items.get(vrow.index) else {
                    return rsx! {};
                };
                rsx! {
                    DiffVirtualItemView {
                        state: render_state.clone(),
                        item: item.clone(),
                        rows: render_rows.clone(),
                        identity: identity.clone(),
                        repo_root,
                        path,
                        path_bytes: path_bytes.clone(),
                        generation,
                        revision,
                        total_rows,
                        gutter_width: gw,
                        onviewedchange,
                    }
                }
            },
        }
    }
}

#[cfg(test)]
mod tests;
