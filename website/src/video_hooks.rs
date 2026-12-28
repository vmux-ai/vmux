#[cfg(target_arch = "wasm32")]
use std::cell::RefCell;
#[cfg(target_arch = "wasm32")]
use std::rc::Rc;

use dioxus::prelude::*;

pub fn use_viewport_activation(container_id: String, active: bool, in_viewport: Signal<bool>) {
    #[cfg(target_arch = "wasm32")]
    let guard = use_hook(|| Rc::new(RefCell::new(None::<wasm::ViewportGuard>)));
    #[cfg(target_arch = "wasm32")]
    {
        let drop_guard = guard.clone();
        use_drop(move || {
            drop_guard.borrow_mut().take();
        });
    }
    use_effect(use_reactive!(|active| {
        #[cfg(target_arch = "wasm32")]
        {
            if active {
                *guard.borrow_mut() = wasm::observe_viewport(&container_id, in_viewport);
            } else {
                guard.borrow_mut().take();
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = (&container_id, active, in_viewport);
        }
    }));
}

pub fn use_player_sync(
    video_id: String,
    mounted: bool,
    rate: f64,
    current_time: Signal<f64>,
    duration: Signal<f64>,
    playing: Signal<bool>,
    on_ended: Option<EventHandler<()>>,
) {
    #[cfg(target_arch = "wasm32")]
    let guard = use_hook(|| Rc::new(RefCell::new(None::<wasm::PlayerGuard>)));
    #[cfg(target_arch = "wasm32")]
    {
        let drop_guard = guard.clone();
        use_drop(move || {
            drop_guard.borrow_mut().take();
        });
    }
    use_effect(use_reactive!(|(mounted, rate)| {
        #[cfg(target_arch = "wasm32")]
        {
            if mounted {
                if guard.borrow().is_none() {
                    *guard.borrow_mut() = wasm::attach_player(
                        &video_id,
                        rate,
                        current_time,
                        duration,
                        playing,
                        on_ended,
                    );
                } else {
                    wasm::set_rate(&video_id, rate);
                }
            } else {
                guard.borrow_mut().take();
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = (
                &video_id,
                mounted,
                rate,
                current_time,
                duration,
                playing,
                on_ended,
            );
        }
    }));
}

pub fn seek_to(video_id: &str, seconds: f64, autoplay: bool) {
    #[cfg(target_arch = "wasm32")]
    wasm::seek_to(video_id, seconds, autoplay);
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = (video_id, seconds, autoplay);
    }
}

pub fn toggle_play(video_id: &str) {
    #[cfg(target_arch = "wasm32")]
    wasm::toggle_play(video_id);
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = video_id;
    }
}

pub fn set_rate(video_id: &str, rate: f64) {
    #[cfg(target_arch = "wasm32")]
    wasm::set_rate(video_id, rate);
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = (video_id, rate);
    }
}

pub fn current_time_of(video_id: &str) -> f64 {
    #[cfg(target_arch = "wasm32")]
    {
        wasm::current_time_of(video_id)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = video_id;
        0.0
    }
}

#[cfg(target_arch = "wasm32")]
mod wasm {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use dioxus::prelude::{EventHandler, ReadableExt, Signal, WritableExt};
    use wasm_bindgen::JsCast;
    use wasm_bindgen::closure::Closure;
    use web_sys::{
        HtmlVideoElement, IntersectionObserver, IntersectionObserverEntry, IntersectionObserverInit,
    };

    pub(super) struct ViewportGuard {
        alive: Rc<Cell<bool>>,
        observer: IntersectionObserver,
        _callback: Closure<dyn FnMut(js_sys::Array)>,
    }

    impl Drop for ViewportGuard {
        fn drop(&mut self) {
            self.alive.set(false);
            self.observer.disconnect();
        }
    }

    pub(super) struct PlayerGuard {
        alive: Rc<Cell<bool>>,
        video: HtmlVideoElement,
        on_time: Closure<dyn FnMut()>,
        on_end: Option<Closure<dyn FnMut()>>,
        on_play: Closure<dyn FnMut()>,
        on_pause: Closure<dyn FnMut()>,
        raf_slot: Rc<RefCell<Option<Closure<dyn FnMut()>>>>,
        raf_id: Rc<Cell<Option<i32>>>,
    }

    impl Drop for PlayerGuard {
        fn drop(&mut self) {
            self.alive.set(false);
            if let Some(id) = self.raf_id.take()
                && let Some(window) = web_sys::window()
            {
                let _ = window.cancel_animation_frame(id);
            }
            self.raf_slot.borrow_mut().take();
            let _ = self.video.remove_event_listener_with_callback(
                "timeupdate",
                self.on_time.as_ref().unchecked_ref(),
            );
            let _ = self.video.remove_event_listener_with_callback(
                "loadedmetadata",
                self.on_time.as_ref().unchecked_ref(),
            );
            let _ = self.video.remove_event_listener_with_callback(
                "seeked",
                self.on_time.as_ref().unchecked_ref(),
            );
            if let Some(on_end) = &self.on_end {
                let _ = self
                    .video
                    .remove_event_listener_with_callback("ended", on_end.as_ref().unchecked_ref());
            }
            let _ = self
                .video
                .remove_event_listener_with_callback("play", self.on_play.as_ref().unchecked_ref());
            let _ = self.video.remove_event_listener_with_callback(
                "pause",
                self.on_pause.as_ref().unchecked_ref(),
            );
            let _ = self.video.remove_attribute("data-player-bound");
        }
    }

    fn find_video(video_id: &str) -> Option<HtmlVideoElement> {
        let document = web_sys::window()?.document()?;
        document
            .get_element_by_id(video_id)?
            .dyn_into::<HtmlVideoElement>()
            .ok()
    }

    pub(super) fn observe_viewport(
        container_id: &str,
        mut in_viewport: Signal<bool>,
    ) -> Option<ViewportGuard> {
        let document = web_sys::window().and_then(|win| win.document())?;
        let target = document.get_element_by_id(container_id)?;
        let alive = Rc::new(Cell::new(true));
        let alive_cb = alive.clone();
        let callback = Closure::<dyn FnMut(js_sys::Array)>::new(move |entries: js_sys::Array| {
            if !alive_cb.get() {
                return;
            }
            for idx in 0..entries.length() {
                if let Ok(entry) = entries.get(idx).dyn_into::<IntersectionObserverEntry>() {
                    let visible = entry.is_intersecting();
                    if *in_viewport.peek() != visible {
                        in_viewport.set(visible);
                    }
                }
            }
        });
        let options = IntersectionObserverInit::new();
        options.set_root_margin("120px 0px");
        let observer =
            IntersectionObserver::new_with_options(callback.as_ref().unchecked_ref(), &options)
                .ok()?;
        observer.observe(&target);
        Some(ViewportGuard {
            alive,
            observer,
            _callback: callback,
        })
    }

    pub(super) fn attach_player(
        video_id: &str,
        rate: f64,
        mut current_time: Signal<f64>,
        mut duration: Signal<f64>,
        mut playing: Signal<bool>,
        on_ended: Option<EventHandler<()>>,
    ) -> Option<PlayerGuard> {
        let video = find_video(video_id)?;
        if video.get_attribute("data-player-bound").is_some() {
            return None;
        }
        let _ = video.set_attribute("data-player-bound", "true");
        let alive = Rc::new(Cell::new(true));

        let v_time = video.clone();
        let alive_time = alive.clone();
        let on_time = Closure::<dyn FnMut()>::new(move || {
            if !alive_time.get() {
                return;
            }
            current_time.set(v_time.current_time());
            let total = v_time.duration();
            if total.is_finite() && total > 0.0 {
                duration.set(total);
            }
        });
        let _ =
            video.add_event_listener_with_callback("timeupdate", on_time.as_ref().unchecked_ref());
        let _ = video
            .add_event_listener_with_callback("loadedmetadata", on_time.as_ref().unchecked_ref());
        let _ = video.add_event_listener_with_callback("seeked", on_time.as_ref().unchecked_ref());

        let on_end = on_ended.map(|handler| {
            let alive_end = alive.clone();
            let cb = Closure::<dyn FnMut()>::new(move || {
                if alive_end.get() {
                    handler.call(());
                }
            });
            let _ = video.add_event_listener_with_callback("ended", cb.as_ref().unchecked_ref());
            cb
        });

        let alive_play = alive.clone();
        let on_play = Closure::<dyn FnMut()>::new(move || {
            if alive_play.get() {
                playing.set(true);
            }
        });
        let _ = video.add_event_listener_with_callback("play", on_play.as_ref().unchecked_ref());

        let alive_pause = alive.clone();
        let on_pause = Closure::<dyn FnMut()>::new(move || {
            if alive_pause.get() {
                playing.set(false);
            }
        });
        let _ = video.add_event_listener_with_callback("pause", on_pause.as_ref().unchecked_ref());

        let (raf_slot, raf_id) =
            start_smooth_raf(video.clone(), alive.clone(), current_time, duration);

        video.set_muted(true);
        video.set_playback_rate(rate);
        let _ = video.play();
        Some(PlayerGuard {
            alive,
            video,
            on_time,
            on_end,
            on_play,
            on_pause,
            raf_slot,
            raf_id,
        })
    }

    fn start_smooth_raf(
        video: HtmlVideoElement,
        alive: Rc<Cell<bool>>,
        mut current_time: Signal<f64>,
        mut duration: Signal<f64>,
    ) -> (
        Rc<RefCell<Option<Closure<dyn FnMut()>>>>,
        Rc<Cell<Option<i32>>>,
    ) {
        let slot: Rc<RefCell<Option<Closure<dyn FnMut()>>>> = Rc::new(RefCell::new(None));
        let raf_id = Rc::new(Cell::new(None));
        let Some(window) = web_sys::window() else {
            return (slot, raf_id);
        };
        let slot_cb = slot.clone();
        let raf_id_cb = raf_id.clone();
        let win_cb = window.clone();
        *slot.borrow_mut() = Some(Closure::<dyn FnMut()>::new(move || {
            raf_id_cb.set(None);
            if !alive.get() || !video.is_connected() {
                return;
            }
            if !video.paused() && !video.ended() {
                current_time.set(video.current_time());
                let total = video.duration();
                if total.is_finite() && total > 0.0 && (*duration.peek() - total).abs() > 0.05 {
                    duration.set(total);
                }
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
        (slot, raf_id)
    }

    pub(super) fn seek_to(video_id: &str, seconds: f64, autoplay: bool) {
        let Some(video) = find_video(video_id) else {
            return;
        };
        video.set_current_time(seconds.max(0.0));
        if autoplay {
            let _ = video.play();
        }
    }

    pub(super) fn toggle_play(video_id: &str) {
        let Some(video) = find_video(video_id) else {
            return;
        };
        if video.paused() {
            let _ = video.play();
        } else {
            let _ = video.pause();
        }
    }

    pub(super) fn set_rate(video_id: &str, rate: f64) {
        let Some(video) = find_video(video_id) else {
            return;
        };
        video.set_playback_rate(rate);
    }

    pub(super) fn current_time_of(video_id: &str) -> f64 {
        let Some(video) = find_video(video_id) else {
            return 0.0;
        };
        let now = video.current_time();
        if now.is_finite() && now >= 0.0 {
            now
        } else {
            0.0
        }
    }
}
