#![allow(non_snake_case)]

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::mem;
use std::rc::Rc;

use dioxus::prelude::*;
use vmux_ui::components::error_state::ErrorState;
use vmux_ui::components::virtual_list::{
    VirtualList, VirtualListRow, VirtualRange, VirtualScrollAlign, VirtualScrollOffset,
};
use vmux_ui::hooks::send;
use vmux_ui::i18n::translate;
use vmux_ui::scroll::{ScrollIntoView, ScrollPreload, ScrolledIntoView, Target};

use crate::event::{
    DiffNextRequest as DiffNextEvent, DiffRetryRequest, DiffSeekRequest, GitDiffRow,
    GitDiffViewport,
};

use geometry::{
    DIFF_LINE_HEIGHT, DIFF_OVERSCAN, DiffFlatItem, DiffVirtualModel, DiffVirtualModelCache,
    ScrollAnchor,
};
use layout::{DiffLayoutCache, DiffLayoutRevision};
use layout_update::{DiffDerived, DiffDerivedCache, ViewedFiles};
use section_body::{DiffNextRequest, DiffNextRequestKey, DiffVirtualItemView};
pub use section_header::GitFooter;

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
    let state = DiffViewState {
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
    };
    let expected_path_count = expected_paths.len();
    let derived_cache = Rc::clone(&state.derived_cache);
    let derived = use_memo(move || {
        let viewport = viewport.read();
        let mut cache = derived_cache.borrow_mut();
        DiffDerived::from((&mut *cache, viewport.as_ref(), *rows_from.read()))
    });
    let layout_derived_cache = Rc::clone(&state.derived_cache);
    let layout_cache = Rc::clone(&state.layout_cache);
    let layout_model_cache = Rc::clone(&state.model_cache);
    let layout_visible_range = Rc::clone(&state.visible_range);
    let layout_pending_anchor = Rc::clone(&state.pending_anchor);
    let layout_identity = identity.clone();
    let layout_revision = use_memo(use_reactive!(|(expected_paths, layout_identity)| {
        derived.read();
        let viewport = viewport.read();
        let rows = display_rows.read();
        let derived = layout_derived_cache.borrow();
        let anchor = {
            let layout = layout_cache.borrow();
            let model = layout_model_cache.borrow();
            if layout.has_viewport
                && viewport
                    .as_ref()
                    .is_some_and(|viewport| viewport.generation == layout.generation)
                && model.identity == *layout_identity
            {
                ScrollAnchor::try_from((&model.model, layout_visible_range.get())).ok()
            } else {
                None
            }
        };
        let mut layout = layout_cache.borrow_mut();
        let previous = layout.version;
        let revision = DiffLayoutRevision::from((
            &mut *layout,
            viewport.as_ref(),
            rows.as_slice(),
            expected_paths.as_slice(),
            &derived.fingerprints,
            *rows_from.read(),
            !path.read().is_empty(),
        ));
        if revision.version != previous {
            *layout_pending_anchor.borrow_mut() = anchor;
        }
        revision
    }));
    let model_layout_cache = Rc::clone(&state.layout_cache);
    let model_cache = Rc::clone(&state.model_cache);
    let model_pending_anchor = Rc::clone(&state.pending_anchor);
    let model_collapsed_files = state.collapsed_files;
    let mut model_scroll_target = state.scroll_target;
    let mut model_anchored_pins = state.anchored_pins;
    let model_identity = identity.clone();
    let model_revision = use_memo(use_reactive!(|(model_identity,)| {
        layout_revision.read();
        let layout = model_layout_cache.borrow();
        let mut cache = model_cache.borrow_mut();
        let same_document = cache.identity == *model_identity;
        let collapsed = model_collapsed_files.read();
        let revision = if cache.layout_version == layout.version
            && cache.identity == *model_identity
            && cache.collapsed == *collapsed
        {
            cache.version
        } else {
            cache.model =
                DiffVirtualModel::from((&layout.layout, model_identity.as_str(), &*collapsed));
            cache.layout_version = layout.version;
            cache.identity.clear();
            cache.identity.push_str(&model_identity);
            cache.collapsed.clone_from(&collapsed);
            cache.version = cache.version.wrapping_add(1).max(1);
            cache.version
        };
        if !same_document {
            model_scroll_target.set(None);
            model_anchored_pins.set(Vec::new());
        }
        if let Some(anchor) = model_pending_anchor.borrow_mut().take()
            && same_document
            && let Some(&header_index) = cache.model.file_headers.get(&anchor.path)
        {
            let count = cache.model.items.len();
            if count > 0 {
                let target = header_index
                    .saturating_add(anchor.row_offset)
                    .min(count.saturating_sub(1));
                let pin_start = target.saturating_sub(anchor.lead_rows);
                let pin_end = target.saturating_add(anchor.tail_rows).min(count);
                model_anchored_pins.set((pin_start..pin_end).collect());
                model_scroll_target.set(Some(target));
            }
        }
        revision
    }));
    let reveal_model_cache = Rc::clone(&state.model_cache);
    let mut revealed_file = state.revealed_file;
    let mut reveal_scroll_target = state.scroll_target;
    let reveal_identity = identity.clone();
    use_effect(use_reactive!(|(reveal_identity,)| {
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
        let key = format!("{reveal_identity}\0{}\0{path}", request.revision);
        if *revealed_file.peek() == key {
            return;
        }
        let cache = reveal_model_cache.borrow();
        let Some(&header_index) = cache.model.file_headers.get(&path) else {
            return;
        };
        let offset = VirtualScrollOffset::from((&cache.model.virtual_layout, header_index)).0;
        revealed_file.set(key);
        if request.behavior == ScrollBehavior::Smooth {
            let _ = ScrolledIntoView::from((ScrollIntoView("git-diff-viewport"), offset));
        } else {
            reveal_scroll_target.set(Some(header_index));
        }
    }));
    let viewed_layout_cache = Rc::clone(&state.layout_cache);
    let mut viewed_files = state.viewed_files;
    let mut viewed_collapsed_files = state.collapsed_files;
    let viewed_identity = identity.clone();
    use_effect(use_reactive!(|(viewed_identity,)| {
        layout_revision.read();
        let layout = viewed_layout_cache.borrow();
        let mut viewed = viewed_files.write();
        let mut collapsed = viewed_collapsed_files.write();
        *viewed = ViewedFiles::from((
            mem::take(&mut *viewed),
            viewed_identity.as_str(),
            &layout.layout,
            &mut *collapsed,
        ));
        if let Some(handler) = onviewedchange {
            let count = layout
                .layout
                .sections
                .iter()
                .filter(|section| !section.placeholder)
                .filter_map(|section| section.file_path.as_deref())
                .filter(|path| viewed.0.contains_key(&format!("{viewed_identity}\0{path}")))
                .count();
            handler.call(count);
        }
    }));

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
    let has_placeholders = state.model_cache.borrow().model.items.iter().any(|item| {
        matches!(
            item,
            DiffFlatItem::FileHeader {
                placeholder: true,
                ..
            } | DiffFlatItem::PlaceholderBody { .. }
        )
    });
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
                    let _ = send(&DiffRetryRequest);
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
                let ctx = load_more_state.range_context.borrow().clone();
                if !ctx.has_placeholders
                    && let Some(key) = ctx.next_request_key
                    && load_more_state.next_request.next.replace(Some(key)) != Some(key)
                    && send(&DiffNextEvent {
                        generation: key.generation,
                        revision: key.revision,
                    })
                    .is_err()
                {
                    load_more_state.next_request.next.set(None);
                }
            },
            on_range_change: move |range| {
                range_state.visible_range.set(range);
                if !range_state.anchored_pins.peek().is_empty()
                    && range_state
                        .scroll_target
                        .peek()
                        .is_some_and(|target| target >= range.start && target < range.end)
                {
                    let mut anchored_pins = range_state.anchored_pins;
                    anchored_pins.set(Vec::new());
                }
                let ctx = range_state.range_context.borrow().clone();
                let cache = range_state.model_cache.borrow();
                let count = cache.model.items.len();
                let (core_start, core_end) = if count == 0 || range.start >= range.end {
                    (0, 0)
                } else {
                    let start = if range.start == 0 {
                        0
                    } else {
                        range
                            .start
                            .saturating_add(DIFF_OVERSCAN)
                            .min(range.end.saturating_sub(1))
                    };
                    let end = if range.end >= count {
                        count
                    } else {
                        range
                            .end
                            .saturating_sub(DIFF_OVERSCAN)
                            .max(start.saturating_add(1))
                            .min(count)
                    };
                    (start, end)
                };
                let mut active_file = range_state.active_file;
                if core_start < core_end {
                    let clamped = core_start.min(count.saturating_sub(1));
                    let mut current_file = None;
                    for item in cache.model.items[..=clamped].iter().rev() {
                        let candidate = match item {
                            DiffFlatItem::SectionGap { .. } => None,
                            DiffFlatItem::FileHeader { file_path, .. }
                            | DiffFlatItem::PlaceholderBody { file_path, .. } => {
                                Some(file_path.as_str())
                            }
                            DiffFlatItem::Line { file_path, .. }
                            | DiffFlatItem::Gap { file_path, .. } => file_path.as_deref(),
                        };
                        if let Some(found) = candidate {
                            current_file = Some(found.to_string());
                            break;
                        }
                    }
                    if let Some(path) = current_file
                        && *active_file.peek() != path
                    {
                        active_file.set(path.clone());
                        if let Some(handler) = ctx.onactivefile {
                            handler.call(path);
                        }
                    }
                }
                let mut placeholder = None;
                'search: for (start, end) in [(core_start, core_end), (range.start, range.end)] {
                    let end = end.min(count);
                    let start = start.min(end);
                    for item in &cache.model.items[start..end] {
                        match item {
                            DiffFlatItem::FileHeader {
                                file_path,
                                placeholder: true,
                                ..
                            }
                            | DiffFlatItem::PlaceholderBody { file_path, .. } => {
                                placeholder = Some(file_path.clone());
                                break 'search;
                            }
                            _ => {}
                        }
                    }
                }
                if let Some(path) = placeholder {
                    if let Some(key) = ctx.next_request_key {
                        let current = (key, path.clone());
                        if range_state.next_request.seek.borrow().as_ref() != Some(&current) {
                            range_state.next_request.seek.borrow_mut().replace(current);
                            if send(&DiffSeekRequest {
                                generation: key.generation,
                                revision: key.revision,
                                path,
                            })
                            .is_err()
                            {
                                range_state.next_request.seek.borrow_mut().take();
                            }
                        }
                    }
                } else if ctx.has_more
                    && !ctx.loading
                    && range.end >= count
                    && count > 0
                    && let Some(key) = ctx.next_request_key
                    && range_state.next_request.next.replace(Some(key)) != Some(key)
                    && send(&DiffNextEvent {
                        generation: key.generation,
                        revision: key.revision,
                    })
                    .is_err()
                {
                    range_state.next_request.next.set(None);
                }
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
