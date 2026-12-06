use dioxus::prelude::*;

pub fn use_viewport_activation(container_id: String, in_viewport: Signal<bool>) {
    use_effect(move || {
        #[cfg(target_arch = "wasm32")]
        wasm::observe_viewport(&container_id, in_viewport);
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = (&container_id, in_viewport);
        }
    });
}

pub fn use_player_sync(
    video_id: String,
    mounted: bool,
    current_time: Signal<f64>,
    duration: Signal<f64>,
    playing: Signal<bool>,
) {
    use_effect(use_reactive!(|mounted| {
        #[cfg(target_arch = "wasm32")]
        if mounted {
            wasm::attach_player(&video_id, current_time, duration, playing);
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = (&video_id, mounted, current_time, duration, playing);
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

pub fn set_muted(video_id: &str, muted: bool) {
    #[cfg(target_arch = "wasm32")]
    wasm::set_muted(video_id, muted);
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = (video_id, muted);
    }
}

#[cfg(target_arch = "wasm32")]
mod wasm {
    use dioxus::prelude::{ReadableExt, Signal, WritableExt};
    use wasm_bindgen::JsCast;
    use wasm_bindgen::closure::Closure;
    use web_sys::{
        HtmlVideoElement, IntersectionObserver, IntersectionObserverEntry, IntersectionObserverInit,
    };

    fn find_video(video_id: &str) -> Option<HtmlVideoElement> {
        let document = web_sys::window()?.document()?;
        document
            .get_element_by_id(video_id)?
            .dyn_into::<HtmlVideoElement>()
            .ok()
    }

    pub(super) fn observe_viewport(container_id: &str, mut in_viewport: Signal<bool>) {
        let Some(document) = web_sys::window().and_then(|win| win.document()) else {
            return;
        };
        let Some(target) = document.get_element_by_id(container_id) else {
            return;
        };
        let callback = Closure::<dyn FnMut(js_sys::Array)>::new(move |entries: js_sys::Array| {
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
        if let Ok(observer) =
            IntersectionObserver::new_with_options(callback.as_ref().unchecked_ref(), &options)
        {
            observer.observe(&target);
            std::mem::forget(observer);
        }
        callback.forget();
    }

    pub(super) fn attach_player(
        video_id: &str,
        mut current_time: Signal<f64>,
        mut duration: Signal<f64>,
        mut playing: Signal<bool>,
    ) {
        let Some(video) = find_video(video_id) else {
            return;
        };
        if video.get_attribute("data-player-bound").is_some() {
            return;
        }
        let _ = video.set_attribute("data-player-bound", "true");

        let v_time = video.clone();
        let on_time = Closure::<dyn FnMut()>::new(move || {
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
        on_time.forget();

        let on_play = Closure::<dyn FnMut()>::new(move || playing.set(true));
        let _ = video.add_event_listener_with_callback("play", on_play.as_ref().unchecked_ref());
        on_play.forget();

        let on_pause = Closure::<dyn FnMut()>::new(move || playing.set(false));
        let _ = video.add_event_listener_with_callback("pause", on_pause.as_ref().unchecked_ref());
        on_pause.forget();

        video.set_muted(true);
        let _ = video.play();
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

    pub(super) fn set_muted(video_id: &str, muted: bool) {
        let Some(video) = find_video(video_id) else {
            return;
        };
        video.set_muted(muted);
    }
}
