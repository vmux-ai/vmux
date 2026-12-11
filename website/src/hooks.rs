use dioxus::prelude::*;

pub fn use_is_mac() -> bool {
    use_hook(|| {
        #[cfg(target_arch = "wasm32")]
        {
            wasm::detect_is_mac()
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            false
        }
    })
}

pub fn use_clipboard_copy() -> Callback<String> {
    use_callback(|_text: String| {
        #[cfg(target_arch = "wasm32")]
        wasm::copy(_text);
    })
}

pub fn use_copy_link() -> Callback<String> {
    use_callback(|_id: String| {
        #[cfg(target_arch = "wasm32")]
        wasm::copy_link(_id);
    })
}

pub fn use_dmg_download() -> Callback<()> {
    use_callback(|()| {
        #[cfg(target_arch = "wasm32")]
        wasm::download();
    })
}

pub fn schedule_after_ms(ms: i32, callback: impl FnOnce() + 'static) {
    #[cfg(target_arch = "wasm32")]
    wasm::schedule_after_ms(ms, callback);
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = (ms, callback);
    }
}

pub fn use_scroll_story(active_chapter: Signal<usize>) {
    #[cfg(target_arch = "wasm32")]
    use_drop(move || {
        wasm::detach_scroll_story();
    });
    use_effect(move || {
        #[cfg(target_arch = "wasm32")]
        wasm::attach_scroll_story(active_chapter);
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = active_chapter;
        }
    });
}

pub fn use_video_chapters(
    video_id: &'static str,
    starts: Vec<f64>,
    active_step: Signal<usize>,
    step_progress: Signal<f64>,
    mounted: bool,
) {
    #[cfg(target_arch = "wasm32")]
    let guards =
        use_hook(|| std::rc::Rc::new(std::cell::RefCell::new(Vec::<wasm::ListenerGuard>::new())));
    #[cfg(target_arch = "wasm32")]
    {
        let drop_guards = guards.clone();
        use_drop(move || {
            drop_guards.borrow_mut().clear();
        });
    }
    use_effect(use_reactive!(|mounted| {
        #[cfg(target_arch = "wasm32")]
        {
            guards.borrow_mut().clear();
            if mounted {
                *guards.borrow_mut() = wasm::attach_video_chapters(
                    video_id,
                    starts.clone(),
                    active_step,
                    step_progress,
                );
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = (video_id, &starts, active_step, step_progress, mounted);
        }
    }));
}

pub fn seek_video(video_id: &'static str, seconds: f64) {
    #[cfg(target_arch = "wasm32")]
    wasm::seek_video(video_id, seconds);
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = (video_id, seconds);
    }
}

pub fn use_section_spy(selector: &'static str, active_id: Signal<String>) {
    #[cfg(target_arch = "wasm32")]
    let guard = use_hook(|| std::rc::Rc::new(std::cell::RefCell::new(None::<wasm::ListenerGuard>)));
    #[cfg(target_arch = "wasm32")]
    {
        let guard_drop = guard.clone();
        use_drop(move || {
            let _ = guard_drop.borrow_mut().take();
        });
    }
    use_effect(move || {
        #[cfg(target_arch = "wasm32")]
        {
            *guard.borrow_mut() = wasm::attach_section_spy(selector, active_id);
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = (selector, active_id);
        }
    });
}

#[derive(Clone, Copy)]
pub struct ActivePopup(pub Signal<Option<&'static str>>);

#[derive(Clone, Copy)]
pub struct PopupState {
    active: Signal<Option<&'static str>>,
    id: &'static str,
}

impl PopupState {
    pub fn is_open(self) -> bool {
        (self.active)() == Some(self.id)
    }

    pub fn toggle(mut self) {
        let next = if self.active.peek().as_ref() == Some(&self.id) {
            None
        } else {
            Some(self.id)
        };
        self.active.set(next);
    }

    pub fn close(mut self) {
        if self.active.peek().as_ref() == Some(&self.id) {
            self.active.set(None);
        }
    }
}

pub fn provide_active_popup() -> ActivePopup {
    let mut active = use_signal(|| None::<&'static str>);
    let ctx = use_context_provider(move || ActivePopup(active));
    use_escape_key(move || {
        if active.try_peek().is_ok_and(|cur| cur.is_some()) {
            let _ = active.try_write().map(|mut state| *state = None);
        }
    });
    ctx
}

pub fn use_popup(root_id: &'static str) -> PopupState {
    let fallback = use_signal(|| None::<&'static str>);
    let active = try_use_context::<ActivePopup>()
        .map(|ctx| ctx.0)
        .unwrap_or(fallback);
    #[cfg(target_arch = "wasm32")]
    let guard = use_hook(|| std::rc::Rc::new(std::cell::RefCell::new(None::<wasm::ListenerGuard>)));
    #[cfg(target_arch = "wasm32")]
    {
        let guard_drop = guard.clone();
        use_drop(move || {
            let _ = guard_drop.borrow_mut().take();
        });
    }
    use_effect(move || {
        #[cfg(target_arch = "wasm32")]
        {
            *guard.borrow_mut() = wasm::attach_outside_click_popup(root_id, active);
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = (root_id, active);
        }
    });
    PopupState {
        active,
        id: root_id,
    }
}

pub fn use_escape_key(on_escape: impl FnMut() + 'static) {
    let callback = use_hook(move || std::rc::Rc::new(std::cell::RefCell::new(on_escape)));
    #[cfg(target_arch = "wasm32")]
    let guard = use_hook(|| std::rc::Rc::new(std::cell::RefCell::new(None::<wasm::ListenerGuard>)));
    #[cfg(target_arch = "wasm32")]
    {
        let guard_drop = guard.clone();
        use_drop(move || {
            let _ = guard_drop.borrow_mut().take();
        });
    }
    use_effect(move || {
        #[cfg(target_arch = "wasm32")]
        {
            *guard.borrow_mut() = wasm::attach_escape_key(callback.clone());
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = &callback;
        }
    });
}

pub fn open_vmux_deep_link(url: &str) -> bool {
    #[cfg(target_arch = "wasm32")]
    {
        wasm::open_deep_link(url)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = url;
        false
    }
}

#[cfg(target_arch = "wasm32")]
mod wasm {
    use std::cell::{Cell, RefCell};
    use std::collections::HashMap;
    use std::rc::Rc;

    use dioxus::prelude::{ReadableExt, Signal, WritableExt, spawn};
    use serde::Deserialize;
    use wasm_bindgen::JsCast;
    use wasm_bindgen::closure::Closure;
    use wasm_bindgen_futures::JsFuture;
    use web_sys::{Document, Element, HtmlAnchorElement, HtmlVideoElement};

    #[derive(Deserialize)]
    struct Updates {
        downloads: Option<HashMap<String, DownloadEntry>>,
    }

    #[derive(Deserialize)]
    struct DownloadEntry {
        url: String,
    }

    const PLATFORM_KEY: &str = "macos-aarch64";

    pub fn detect_is_mac() -> bool {
        let Some(window) = web_sys::window() else {
            return false;
        };
        let nav = window.navigator();
        if let Ok(ua) = nav.user_agent()
            && ua.contains("Mac")
        {
            return true;
        }
        if let Ok(platform) = nav.platform()
            && platform.contains("Mac")
        {
            return true;
        }
        false
    }

    pub fn copy(text: String) {
        spawn(async move {
            if let Some(window) = web_sys::window() {
                let _ = JsFuture::from(window.navigator().clipboard().write_text(&text)).await;
            }
        });
    }

    pub fn copy_link(id: String) {
        spawn(async move {
            if let Some(window) = web_sys::window() {
                let loc = window.location();
                let origin = loc.origin().unwrap_or_default();
                let path = loc.pathname().unwrap_or_default();
                let url = format!("{origin}{path}#{id}");
                let _ = JsFuture::from(window.navigator().clipboard().write_text(&url)).await;
            }
        });
    }

    pub fn download() {
        spawn(async move {
            let _ = trigger_download().await;
        });
    }

    pub fn schedule_after_ms(ms: i32, callback: impl FnOnce() + 'static) {
        let Some(window) = web_sys::window() else {
            return;
        };
        let closure = Closure::once_into_js(callback);
        let _ = window
            .set_timeout_with_callback_and_timeout_and_arguments_0(closure.unchecked_ref(), ms);
    }

    thread_local! {
        static SCROLL_ATTACHED: Cell<bool> = const { Cell::new(false) };
        static ACTIVE_CHAPTER: RefCell<Option<Signal<usize>>> = const { RefCell::new(None) };
    }

    pub fn detach_scroll_story() {
        ACTIVE_CHAPTER.with(|slot| *slot.borrow_mut() = None);
    }

    pub fn attach_scroll_story(active_chapter: Signal<usize>) {
        ACTIVE_CHAPTER.with(|slot| *slot.borrow_mut() = Some(active_chapter));
        let Some(window) = web_sys::window() else {
            return;
        };
        apply_scroll_frame();
        if SCROLL_ATTACHED.with(Cell::get) {
            return;
        }
        SCROLL_ATTACHED.with(|attached| attached.set(true));

        let scheduled = Rc::new(Cell::new(false));
        let trigger = {
            let scheduled = scheduled.clone();
            let window = window.clone();
            Closure::<dyn FnMut()>::new(move || {
                if scheduled.get() {
                    return;
                }
                scheduled.set(true);
                let scheduled_inner = scheduled.clone();
                let frame = Closure::once_into_js(move || {
                    scheduled_inner.set(false);
                    apply_scroll_frame();
                });
                let _ = window.request_animation_frame(frame.unchecked_ref());
            })
        };
        let _ = window.add_event_listener_with_callback("scroll", trigger.as_ref().unchecked_ref());
        let _ = window.add_event_listener_with_callback("resize", trigger.as_ref().unchecked_ref());
        trigger.forget();
    }

    fn apply_scroll_frame() {
        let Some(window) = web_sys::window() else {
            return;
        };
        let Some(document) = window.document() else {
            return;
        };
        let viewport_height = window
            .inner_height()
            .ok()
            .and_then(|value| value.as_f64())
            .unwrap_or(900.0);
        update_parallax_layers(&document, viewport_height);
        update_story_progress(&document, viewport_height);
    }

    fn update_parallax_layers(document: &Document, viewport_height: f64) {
        let viewport_center = viewport_height * 0.5;
        if let Ok(nodes) = document.query_selector_all("[data-parallax]") {
            for index in 0..nodes.length() {
                let Some(element) = nodes
                    .item(index)
                    .and_then(|node| node.dyn_into::<Element>().ok())
                else {
                    continue;
                };
                let speed = element
                    .get_attribute("data-parallax")
                    .and_then(|raw| raw.parse::<f64>().ok())
                    .unwrap_or(0.0);
                let rect = element.get_bounding_client_rect();
                let center = rect.top() + rect.height() * 0.5;
                let delta = ((center - viewport_center) * speed).clamp(-48.0, 48.0);
                let _ = element.set_attribute("style", &format!("--parallax-y:{delta:.1}px"));
            }
        }
        if let Ok(nodes) = document.query_selector_all("[data-scroll-stage]") {
            for index in 0..nodes.length() {
                let Some(element) = nodes
                    .item(index)
                    .and_then(|node| node.dyn_into::<Element>().ok())
                else {
                    continue;
                };
                let rect = element.get_bounding_client_rect();
                let progress =
                    ((viewport_height - rect.top()) / (viewport_height * 0.65)).clamp(0.0, 1.0);
                let _ = element.set_attribute("style", &format!("--stage-p:{progress:.3}"));
            }
        }
        if let Ok(nodes) = document.query_selector_all("[data-scroll-scale]") {
            for index in 0..nodes.length() {
                let Some(element) = nodes
                    .item(index)
                    .and_then(|node| node.dyn_into::<Element>().ok())
                else {
                    continue;
                };
                let rect = element.get_bounding_client_rect();
                let center = rect.top() + rect.height() * 0.5;
                let dist =
                    ((center - viewport_center).abs() / (viewport_height * 0.85)).clamp(0.0, 1.0);
                let scale = 1.0 - dist * 0.045;
                let shift = ((center - viewport_center) * 0.05).clamp(-26.0, 26.0);
                let _ = element.set_attribute(
                    "style",
                    &format!("--card-scale:{scale:.4};--parallax-y:{shift:.1}px"),
                );
            }
        }
    }

    fn update_story_progress(document: &Document, viewport_height: f64) {
        let viewport_center = viewport_height * 0.5;
        if let Some(root) = document.query_selector("[data-story-root]").ok().flatten() {
            let rect = root.get_bounding_client_rect();
            let travel = (rect.height() - viewport_height * 0.55).max(1.0);
            let progress = ((viewport_height * 0.38 - rect.top()) / travel).clamp(0.0, 1.0);
            if let Some(rail) = document.query_selector("[data-story-rail]").ok().flatten() {
                let _ = rail.set_attribute("style", &format!("--story-progress:{progress:.3}"));
            }
            if let Some(stage) = document.query_selector("[data-story-stage]").ok().flatten() {
                let drift = ((progress - 0.5) * -22.0).clamp(-16.0, 16.0);
                let _ = stage.set_attribute(
                    "style",
                    &format!("--stage-drift:{drift:.1}px;--story-progress:{progress:.3}"),
                );
            }
        }
        if let Ok(steps) = document.query_selector_all("[data-story-step]")
            && steps.length() > 0
        {
            let mut best_idx = 0usize;
            let mut best_dist = f64::INFINITY;
            for index in 0..steps.length() {
                let Some(element) = steps
                    .item(index)
                    .and_then(|node| node.dyn_into::<Element>().ok())
                else {
                    continue;
                };
                let rect = element.get_bounding_client_rect();
                let center = rect.top() + rect.height() * 0.5;
                let dist = (center - viewport_center * 0.92).abs();
                if dist < best_dist {
                    best_dist = dist;
                    best_idx = element
                        .get_attribute("data-story-step")
                        .and_then(|raw| raw.parse::<usize>().ok())
                        .unwrap_or(index as usize);
                }
            }
            ACTIVE_CHAPTER.with(|slot| {
                if let Some(mut signal) = *slot.borrow()
                    && *signal.peek() != best_idx
                {
                    signal.set(best_idx);
                }
            });
        }
    }

    pub(super) fn seek_video(video_id: &str, seconds: f64) {
        let Some(window) = web_sys::window() else {
            return;
        };
        let Some(document) = window.document() else {
            return;
        };
        let Some(element) = document.get_element_by_id(video_id) else {
            return;
        };
        let Ok(video) = element.dyn_into::<HtmlVideoElement>() else {
            return;
        };
        video.set_current_time(seconds);
        let _ = video.play();
    }

    pub(super) fn attach_video_chapters(
        video_id: &'static str,
        starts: Vec<f64>,
        mut active_step: Signal<usize>,
        mut step_progress: Signal<f64>,
    ) -> Vec<ListenerGuard> {
        let Some(window) = web_sys::window() else {
            return Vec::new();
        };
        let Some(document) = window.document() else {
            return Vec::new();
        };
        let Some(element) = document.get_element_by_id(video_id) else {
            return Vec::new();
        };
        let Ok(video) = element.dyn_into::<HtmlVideoElement>() else {
            return Vec::new();
        };
        let alive = Rc::new(Cell::new(true));
        let update_progress = {
            let video = video.clone();
            let starts = starts.clone();
            let alive = alive.clone();
            move || {
                if !alive.get() {
                    return;
                }
                let now = video.current_time();
                let duration = video.duration();
                let total = if duration.is_finite() && duration > 0.0 {
                    duration
                } else {
                    22.0
                };
                let mut idx = 0usize;
                for (i, &start) in starts.iter().enumerate() {
                    if now + 0.05 >= start {
                        idx = i;
                    }
                }
                let start = starts[idx];
                let end = starts.get(idx + 1).copied().unwrap_or(total);
                let span = (end - start).max(0.1);
                let pct = ((now - start) / span).clamp(0.0, 1.0);
                if *active_step.peek() != idx {
                    active_step.set(idx);
                }
                step_progress.set(pct);
            }
        };
        let mut guards = Vec::new();
        for event_type in ["timeupdate", "seeked"] {
            let mut update = update_progress.clone();
            let cb = Closure::<dyn FnMut(web_sys::Event)>::new(move |_| update());
            let _ = video.add_event_listener_with_callback(event_type, cb.as_ref().unchecked_ref());
            guards.push(ListenerGuard {
                target: video.clone().into(),
                event_type,
                capture: false,
                alive: alive.clone(),
                callback: cb,
                raf: None,
            });
        }

        let raf_guard = start_chapter_raf(
            window.clone(),
            video.clone(),
            alive.clone(),
            update_progress,
        );
        attach_video_viewport(window, video, alive, &mut guards, raf_guard);
        guards
    }

    type ChapterRafState = (
        web_sys::Window,
        Rc<Cell<Option<i32>>>,
        Rc<RefCell<Option<Closure<dyn FnMut()>>>>,
    );

    fn attach_video_viewport(
        window: web_sys::Window,
        video: HtmlVideoElement,
        alive: Rc<Cell<bool>>,
        guards: &mut Vec<ListenerGuard>,
        raf: Option<ChapterRafState>,
    ) {
        video.set_muted(true);
        let sync_viewport = {
            let video = video.clone();
            let window = window.clone();
            let alive = alive.clone();
            move || {
                if !alive.get() {
                    return;
                }
                let vh = window
                    .inner_height()
                    .ok()
                    .and_then(|value| value.as_f64())
                    .unwrap_or(800.0);
                let rect = video.get_bounding_client_rect();
                let visible = rect.height() > 0.0 && rect.bottom() > 40.0 && rect.top() < vh - 40.0;
                if visible {
                    video.set_muted(true);
                    if video.paused() {
                        let _ = video.play();
                    }
                } else if !video.paused() {
                    let _ = video.pause();
                }
            }
        };
        sync_viewport();
        let on_canplay = {
            let sync = sync_viewport.clone();
            Closure::<dyn FnMut(web_sys::Event)>::new(move |_| sync())
        };
        let _ =
            video.add_event_listener_with_callback("canplay", on_canplay.as_ref().unchecked_ref());
        guards.push(ListenerGuard {
            target: video.into(),
            event_type: "canplay",
            capture: false,
            alive: alive.clone(),
            callback: on_canplay,
            raf,
        });
        let on_scroll = Closure::<dyn FnMut(web_sys::Event)>::new(move |_| sync_viewport());
        let _ =
            window.add_event_listener_with_callback("scroll", on_scroll.as_ref().unchecked_ref());
        guards.push(ListenerGuard {
            target: window.into(),
            event_type: "scroll",
            capture: false,
            alive,
            callback: on_scroll,
            raf: None,
        });
    }

    fn start_chapter_raf(
        window: web_sys::Window,
        video: HtmlVideoElement,
        alive: Rc<Cell<bool>>,
        mut update: impl FnMut() + 'static,
    ) -> Option<ChapterRafState> {
        let slot: Rc<RefCell<Option<Closure<dyn FnMut()>>>> = Rc::new(RefCell::new(None));
        let raf_id = Rc::new(Cell::new(None));
        let slot_cb = slot.clone();
        let raf_id_cb = raf_id.clone();
        let win_cb = window.clone();
        *slot.borrow_mut() = Some(Closure::<dyn FnMut()>::new(move || {
            raf_id_cb.set(None);
            if !alive.get() || !video.is_connected() {
                return;
            }
            if !video.paused() && !video.ended() {
                update();
            }
            if let Some(cb) = slot_cb.borrow().as_ref()
                && let Ok(id) = win_cb.request_animation_frame(cb.as_ref().unchecked_ref())
            {
                raf_id_cb.set(Some(id));
            }
        }));
        if let Some(cb) = slot.borrow().as_ref()
            && let Ok(id) = window.request_animation_frame(cb.as_ref().unchecked_ref())
        {
            raf_id.set(Some(id));
        }
        Some((window, raf_id, slot))
    }

    pub(super) struct ListenerGuard {
        target: web_sys::EventTarget,
        event_type: &'static str,
        capture: bool,
        alive: Rc<Cell<bool>>,
        callback: Closure<dyn FnMut(web_sys::Event)>,
        raf: Option<ChapterRafState>,
    }

    impl Drop for ListenerGuard {
        fn drop(&mut self) {
            self.alive.set(false);
            if let Some((window, raf_id, slot)) = self.raf.take() {
                if let Some(id) = raf_id.take() {
                    let _ = window.cancel_animation_frame(id);
                }
                let _ = slot.borrow_mut().take();
            }
            let _ = self.target.remove_event_listener_with_callback_and_bool(
                self.event_type,
                self.callback.as_ref().unchecked_ref(),
                self.capture,
            );
        }
    }

    pub(super) fn attach_section_spy(
        selector: &'static str,
        mut active_id: Signal<String>,
    ) -> Option<ListenerGuard> {
        let window = web_sys::window()?;
        let document = window.document()?;
        let alive = Rc::new(Cell::new(true));
        let alive_cb = alive.clone();
        let win_cb = window.clone();
        let mut update = move || {
            if !alive_cb.get() {
                return;
            }
            let vh = win_cb
                .inner_height()
                .ok()
                .and_then(|value| value.as_f64())
                .unwrap_or(800.0);
            let line = vh * 0.35;
            let Ok(nodes) = document.query_selector_all(selector) else {
                return;
            };
            let mut current = String::new();
            let mut last_id = String::new();
            for index in 0..nodes.length() {
                if let Some(element) = nodes
                    .item(index)
                    .and_then(|node| node.dyn_into::<Element>().ok())
                {
                    let id = element.id();
                    if !id.is_empty() {
                        last_id = id.clone();
                        if current.is_empty() {
                            current = id.clone();
                        }
                        if element.get_bounding_client_rect().top() <= line {
                            current = id;
                        }
                    }
                }
            }
            if !last_id.is_empty()
                && let Ok(scroll_y) = win_cb.scroll_y()
                && let Some(doc_el) = document.document_element()
                && scroll_y + vh >= f64::from(doc_el.scroll_height()) - 2.0
            {
                current = last_id;
            }
            if !current.is_empty()
                && active_id
                    .try_peek()
                    .is_ok_and(|existing| *existing != current)
            {
                let selector = format!("aside a[data-sidebar-slug=\"{current}\"]");
                let _ = active_id.try_write().map(|mut slot| *slot = current);
                if let Ok(Some(link)) = document.query_selector(&selector) {
                    let options = web_sys::ScrollIntoViewOptions::new();
                    options.set_block(web_sys::ScrollLogicalPosition::Nearest);
                    link.scroll_into_view_with_scroll_into_view_options(&options);
                }
            }
        };
        update();
        let callback = Closure::wrap(Box::new(move |_event: web_sys::Event| {
            update();
        }) as Box<dyn FnMut(web_sys::Event)>);
        let target: web_sys::EventTarget = window.into();
        let _ =
            target.add_event_listener_with_callback("scroll", callback.as_ref().unchecked_ref());
        Some(ListenerGuard {
            target,
            event_type: "scroll",
            capture: false,
            alive,
            callback,
            raf: None,
        })
    }

    pub(super) fn attach_outside_click_popup(
        root_id: &'static str,
        mut active: Signal<Option<&'static str>>,
    ) -> Option<ListenerGuard> {
        let window = web_sys::window()?;
        let document = window.document()?;
        let alive = Rc::new(Cell::new(true));
        let alive_cb = alive.clone();
        let doc = document.clone();
        let callback = Closure::wrap(Box::new(move |event: web_sys::Event| {
            if !alive_cb.get() {
                return;
            }
            if !active
                .try_peek()
                .is_ok_and(|current| *current == Some(root_id))
            {
                return;
            }
            let inside = doc
                .get_element_by_id(root_id)
                .and_then(|root| {
                    event
                        .target()
                        .and_then(|target| target.dyn_into::<web_sys::Node>().ok())
                        .map(|node| root.contains(Some(&node)))
                })
                .unwrap_or(false);
            if !inside {
                let _ = active.try_write().map(|mut state| {
                    if *state == Some(root_id) {
                        *state = None;
                    }
                });
            }
        }) as Box<dyn FnMut(web_sys::Event)>);
        let target: web_sys::EventTarget = document.into();
        let _ = target.add_event_listener_with_callback_and_bool(
            "pointerdown",
            callback.as_ref().unchecked_ref(),
            true,
        );
        Some(ListenerGuard {
            target,
            event_type: "pointerdown",
            capture: true,
            alive,
            callback,
            raf: None,
        })
    }

    pub(super) fn attach_escape_key(
        callback: Rc<RefCell<impl FnMut() + 'static>>,
    ) -> Option<ListenerGuard> {
        let window = web_sys::window()?;
        let document = window.document()?;
        let alive = Rc::new(Cell::new(true));
        let guard_flag = alive.clone();
        let on_keydown = Closure::wrap(Box::new(move |event: web_sys::Event| {
            if !guard_flag.get() {
                return;
            }
            let is_escape =
                js_sys::Reflect::get(event.as_ref(), &wasm_bindgen::JsValue::from_str("key"))
                    .ok()
                    .and_then(|value| value.as_string())
                    .is_some_and(|key| key == "Escape");
            if is_escape {
                (callback.borrow_mut())();
            }
        }) as Box<dyn FnMut(web_sys::Event)>);
        let target: web_sys::EventTarget = document.into();
        let _ =
            target.add_event_listener_with_callback("keydown", on_keydown.as_ref().unchecked_ref());
        Some(ListenerGuard {
            target,
            event_type: "keydown",
            capture: false,
            alive,
            callback: on_keydown,
            raf: None,
        })
    }

    pub(super) fn open_deep_link(url: &str) -> bool {
        let Some(window) = web_sys::window() else {
            return false;
        };
        if emit_via_cef_bridge(&window, url) {
            return true;
        }
        let _ = window.location().set_href(url);
        false
    }

    fn emit_via_cef_bridge(window: &web_sys::Window, url: &str) -> bool {
        let Ok(cef) =
            js_sys::Reflect::get(window.as_ref(), &wasm_bindgen::JsValue::from_str("cef"))
        else {
            return false;
        };
        if cef.is_undefined() || cef.is_null() {
            return false;
        }
        let Ok(emit) = js_sys::Reflect::get(&cef, &wasm_bindgen::JsValue::from_str("emit")) else {
            return false;
        };
        let Ok(emit) = emit.dyn_into::<js_sys::Function>() else {
            return false;
        };
        let payload = js_sys::Object::new();
        let _ = js_sys::Reflect::set(
            &payload,
            &wasm_bindgen::JsValue::from_str("channel"),
            &wasm_bindgen::JsValue::from_str("vmux-deep-link"),
        );
        let _ = js_sys::Reflect::set(
            &payload,
            &wasm_bindgen::JsValue::from_str("url"),
            &wasm_bindgen::JsValue::from_str(url),
        );
        emit.call1(&cef, &payload).is_ok()
    }

    async fn trigger_download() -> Result<(), String> {
        let response = gloo_net::http::Request::get("/updates.json")
            .send()
            .await
            .map_err(|e| e.to_string())?;
        let updates: Updates = response.json().await.map_err(|e| e.to_string())?;
        let url = updates
            .downloads
            .as_ref()
            .and_then(|d| d.get(PLATFORM_KEY))
            .map(|d| d.url.clone())
            .ok_or("no download url for platform")?;

        let window = web_sys::window().ok_or("no window")?;
        let document = window.document().ok_or("no document")?;
        let body = document.body().ok_or("no body")?;
        let anchor: HtmlAnchorElement = document
            .create_element("a")
            .map_err(|_| "create_element failed")?
            .dyn_into()
            .map_err(|_| "not an anchor")?;
        anchor.set_href(&url);
        anchor.set_target("_blank");
        anchor.set_rel("noopener");
        body.append_child(&anchor).map_err(|_| "append failed")?;
        anchor.click();
        body.remove_child(&anchor).map_err(|_| "remove failed")?;
        Ok(())
    }
}
