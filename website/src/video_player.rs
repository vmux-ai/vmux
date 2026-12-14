use dioxus::prelude::*;

use crate::demos::{DemoChapter, DemoEntry};
use crate::framework::{ClientSwitcherBar, ClientVariantStage};
use crate::i18n::{t, t_or};
use crate::lightbox::{ExpandVideoButton, LightboxMedia};
use crate::video_hooks::{
    current_time_of, seek_to, set_rate, toggle_play, use_player_sync, use_viewport_activation,
};

const PLAYBACK_RATES: &[f64] = &[1.0, 1.5, 2.0];

pub fn format_timecode(seconds: f64) -> String {
    let clamped = seconds.max(0.0).floor() as u64;
    let mins = clamped / 60;
    let secs = clamped % 60;
    format!("{mins}:{secs:02}")
}

pub fn active_chapter_index(chapters: &[DemoChapter], now: f64) -> usize {
    let mut active = 0usize;
    for (idx, chapter) in chapters.iter().enumerate() {
        if now + 0.05 >= chapter.start_sec {
            active = idx;
        }
    }
    active
}

pub fn chapter_bounds(chapters: &[DemoChapter], idx: usize, total: f64) -> (f64, f64) {
    let start = chapters.get(idx).map(|c| c.start_sec).unwrap_or(0.0);
    let end = chapters
        .get(idx + 1)
        .map(|next| next.start_sec)
        .unwrap_or(total)
        .max(start + 0.1);
    (start, end)
}

#[component]
pub fn ChapterVideoPlayer(
    entry: &'static DemoEntry,
    media_base_url: String,
    #[props(default = false)] always_mounted: bool,
    #[props(default = false)] side_chapters: bool,
    #[props(default)] on_ended: Option<EventHandler<()>>,
) -> Element {
    let container_id = format!("player-shell-{}", entry.slug);
    let video_id = format!("player-video-{}", entry.slug);
    let video_src = entry.video_url(&media_base_url);
    let poster_src = entry.poster_url(&media_base_url);

    let in_viewport = use_signal(|| always_mounted);
    let mut active_client = use_signal(|| 0usize);
    let mut user_activated = use_signal(|| always_mounted);
    let mut current_time = use_signal(|| 0.0f64);
    let duration = use_signal(|| entry.duration_sec.max(1.0));
    let mut playing = use_signal(|| false);
    let mut rate_idx = use_signal(|| 0usize);
    let mut pending_seek = use_signal(|| Option::<f64>::None);

    let desktop_visible = active_client() == 0;
    if !always_mounted {
        use_viewport_activation(container_id.clone(), desktop_visible, in_viewport);
    }

    let current_rate = PLAYBACK_RATES[rate_idx() % PLAYBACK_RATES.len()];
    let mounted = desktop_visible && (always_mounted || in_viewport() || user_activated());
    use_player_sync(
        video_id.clone(),
        mounted,
        current_rate,
        current_time,
        duration,
        playing,
        on_ended,
    );

    let video_id_seek = video_id.clone();
    use_effect(move || {
        let is_mounted =
            active_client() == 0 && (always_mounted || in_viewport() || user_activated());
        if is_mounted && let Some(target) = pending_seek() {
            seek_to(&video_id_seek, target, true);
            pending_seek.set(None);
        }
    });

    let total = duration().max(entry.duration_sec).max(1.0);
    let now = current_time().clamp(0.0, total);
    let current = active_chapter_index(&entry.chapters, now);

    let video_id_key = video_id.clone();
    let video_id_play = video_id.clone();
    let video_id_rate = video_id.clone();
    let video_id_expand = video_id.clone();
    let lightbox = try_use_context::<Signal<Option<LightboxMedia>>>();
    let expand_src = video_src.clone();
    let expand_poster = poster_src.clone();
    let expand_alt = entry.alt.clone();
    let key_expand_src = video_src.clone();
    let key_expand_poster = poster_src.clone();
    let key_expand_alt = entry.alt.clone();
    let key_expand_vid = video_id.clone();
    let stage_tone = if entry.slug == "hero" {
        "media-stage media-stage-wallpaper"
    } else if entry.slug == "framework" {
        "media-stage media-stage-framework"
    } else {
        match entry.group {
            crate::demos::DemoGroup::Everyday => "media-stage media-stage-everyday",
            crate::demos::DemoGroup::Developers => "media-stage media-stage-developers",
        }
    };

    rsx! {
        div { class: "space-y-4",
            if !entry.variants.is_empty() {
                {
                    let mut clients = vec!["Desktop"];
                    for variant in &entry.variants {
                        clients.push(variant.client.label());
                    }
                    rsx! {
                        ClientSwitcherBar {
                            clients,
                            active: active_client(),
                            onselect: move |idx| active_client.set(idx),
                        }
                    }
                }
            }
            if active_client() > 0
                && let Some(variant) = entry.variants.get(active_client() - 1)
            {
                ClientVariantStage { variant: variant.clone() }
            } else {
        div {
            id: "{container_id}",
            tabindex: "0",
            aria_label: "{entry.title} chaptered demo video",
            class: if side_chapters {
                "grid gap-6 focus:outline-none focus-visible:ring-1 focus-visible:ring-text/40 lg:grid-cols-[minmax(0,1fr)_18.5rem] lg:items-start"
            } else {
                "focus:outline-none focus-visible:ring-1 focus-visible:ring-text/40"
            },
            onkeydown: move |event| match event.key() {
                Key::ArrowLeft => {
                    let prev = current.saturating_sub(1);
                    let target = entry.chapters.get(prev).map(|c| c.start_sec).unwrap_or(0.0);
                    user_activated.set(true);
                    current_time.set(target);
                    if mounted {
                        seek_to(&video_id_key, target, true);
                    } else {
                        pending_seek.set(Some(target));
                    }
                }
                Key::ArrowRight => {
                    let next = (current + 1).min(entry.chapters.len().saturating_sub(1));
                    let target = entry.chapters.get(next).map(|c| c.start_sec).unwrap_or(0.0);
                    user_activated.set(true);
                    current_time.set(target);
                    if mounted {
                        seek_to(&video_id_key, target, true);
                    } else {
                        pending_seek.set(Some(target));
                    }
                }
                Key::Character(ref ch) if ch == " " => {
                    event.prevent_default();
                    user_activated.set(true);
                    if mounted {
                        toggle_play(&video_id_key);
                    }
                }
                Key::Character(ref ch) if ch.eq_ignore_ascii_case("f") => {
                    event.prevent_default();
                    if let Some(mut slot) = lightbox {
                        let start_time = if mounted {
                            current_time_of(&key_expand_vid)
                        } else {
                            now
                        };
                        slot.set(Some(LightboxMedia::Video {
                            src: key_expand_src.clone(),
                            poster: key_expand_poster.clone(),
                            alt: key_expand_alt.clone(),
                            start_time,
                            rate: current_rate,
                        }));
                    }
                }
                _ => {}
            },

            div { class: "{stage_tone}",
                div { class: "media-window group relative w-full",
                if mounted {
                    video {
                        id: "{video_id}",
                        class: "block h-auto w-full cursor-pointer",
                        src: "{video_src}",
                        poster: "{poster_src}",
                        autoplay: true,
                        muted: true,
                        r#loop: on_ended.is_none(),
                        playsinline: true,
                        preload: "metadata",
                        aria_label: "{entry.alt}",
                        onclick: move |_| toggle_play(&video_id),
                    }
                    div { class: "pointer-events-none absolute bottom-3 right-3 z-10 flex items-center gap-1 rounded-full border border-border bg-bg/80 px-1.5 py-1 font-mono text-[11px] text-text-muted opacity-0 backdrop-blur-md transition-opacity duration-150 group-hover:opacity-100 group-focus-within:opacity-100",
                        button {
                            r#type: "button",
                            aria_label: if playing() { t("ui-pause") } else { t("ui-play") },
                            title: if playing() { t("ui-pause") } else { t("ui-play") },
                            class: "pointer-events-auto inline-flex h-6 w-6 cursor-pointer items-center justify-center rounded-full text-text hover:bg-text/[0.1]",
                            onclick: move |event| {
                                event.stop_propagation();
                                toggle_play(&video_id_play);
                            },
                            if playing() {
                                svg {
                                    class: "h-3 w-3",
                                    view_box: "0 0 24 24",
                                    fill: "currentColor",
                                    "aria-hidden": "true",
                                    rect { x: "6", y: "4", width: "4", height: "16", rx: "1" }
                                    rect { x: "14", y: "4", width: "4", height: "16", rx: "1" }
                                }
                            } else {
                                svg {
                                    class: "h-3 w-3 translate-x-[0.5px]",
                                    view_box: "0 0 24 24",
                                    fill: "currentColor",
                                    "aria-hidden": "true",
                                    polygon { points: "6 4 20 12 6 20 6 4" }
                                }
                            }
                        }
                        span { class: "px-1 text-text-faint",
                            "{format_timecode(now)} / {format_timecode(total)}"
                        }
                        button {
                            r#type: "button",
                            aria_label: "Change playback speed",
                            class: "pointer-events-auto cursor-pointer rounded-full px-2 py-0.5 text-text-muted hover:bg-text/[0.1] hover:text-text",
                            onclick: move |event| {
                                event.stop_propagation();
                                let next_idx = (rate_idx() + 1) % PLAYBACK_RATES.len();
                                rate_idx.set(next_idx);
                                set_rate(&video_id_rate, PLAYBACK_RATES[next_idx]);
                            },
                            "{current_rate}x"
                        }
                        ExpandVideoButton {
                            src: expand_src,
                            poster: expand_poster,
                            alt: expand_alt,
                            video_id: Some(video_id_expand),
                            rate: current_rate,
                            inline: true,
                        }
                    }
                } else {
                    button {
                        r#type: "button",
                        class: "relative block w-full cursor-pointer border-0 p-0 text-left",
                        onclick: move |_| {
                            user_activated.set(true);
                            playing.set(true);
                        },
                        img {
                            src: "{poster_src}",
                            alt: "{entry.alt}",
                            loading: "lazy",
                            class: "block h-auto w-full opacity-95 transition-opacity duration-200 group-hover:opacity-100",
                        }
                        span { class: "absolute bottom-3 right-3 inline-flex items-center gap-1.5 rounded-full border border-border bg-bg/80 px-3 py-1 font-mono text-[11px] text-text backdrop-blur-md",
                            "▶ {format_timecode(total)}"
                        }
                    }
                }
                }
            }

            if side_chapters {
                ol {
                    role: "group",
                    aria_label: "Chapter timeline",
                    class: "m-0 flex list-none flex-col border-l border-border",
                    for (idx, chapter) in entry.chapters.iter().enumerate() {
                        {
                            let (start, end) = chapter_bounds(&entry.chapters, idx, total);
                            let fill_pct = if idx < current {
                                100.0
                            } else if idx == current {
                                ((now - start) / (end - start)).clamp(0.0, 1.0) * 100.0
                            } else {
                                0.0
                            };
                            let vid = format!("player-video-{}", entry.slug);
                            let ch_title = t_or(
                                &format!("demo-{}-c{}-title", entry.slug, idx + 1),
                                &chapter.title,
                            );
                            let ch_detail = t_or(
                                &format!("demo-{}-c{}-detail", entry.slug, idx + 1),
                                &chapter.detail,
                            );
                            rsx! {
                                li {
                                    button {
                                        r#type: "button",
                                        aria_pressed: if idx == current { "true" } else { "false" },
                                        class: "-ml-px relative flex w-full cursor-pointer items-baseline gap-3 border-l-2 border-transparent py-2.5 pl-4 pr-2 text-left transition-colors duration-150 hover:border-border-strong focus:outline-none focus-visible:ring-1 focus-visible:ring-text/40",
                                        onclick: move |_| {
                                            user_activated.set(true);
                                            current_time.set(start);
                                            if mounted {
                                                seek_to(&vid, start, true);
                                            } else {
                                                pending_seek.set(Some(start));
                                            }
                                        },
                                        if idx == current {
                                            span {
                                                aria_hidden: "true",
                                                class: "pointer-events-none absolute -left-[2px] top-0 h-full w-[2px] bg-text/20",
                                            }
                                            span {
                                                aria_hidden: "true",
                                                class: "pointer-events-none absolute -left-[2px] top-0 w-[2px] bg-text will-change-[height]",
                                                style: "height: {fill_pct:.2}%",
                                            }
                                        }
                                        span { class: if idx == current { "shrink-0 font-mono text-[11px] text-text" } else { "shrink-0 font-mono text-[11px] text-text-faint" },
                                            "0{idx + 1}"
                                        }
                                        div { class: "min-w-0 flex-1",
                                            div { class: "flex items-baseline justify-between gap-2",
                                                p { class: if idx == current { "text-sm font-medium text-text" } else { "text-sm font-medium text-text-muted" },
                                                    "{ch_title}"
                                                }
                                                span { class: "shrink-0 font-mono text-[10px] text-text-faint",
                                                    "{format_timecode(start)}"
                                                }
                                            }
                                            div {
                                                class: if idx == current {
                                                    "grid grid-rows-[1fr] opacity-100 transition-[grid-template-rows,opacity] duration-300 ease-out"
                                                } else {
                                                    "grid grid-rows-[0fr] opacity-0 transition-[grid-template-rows,opacity] duration-300 ease-out"
                                                },
                                                div { class: "overflow-hidden",
                                                    p { class: "pt-1 text-xs leading-relaxed text-text-muted",
                                                        "{ch_detail}"
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            } else {
                div {
                    role: "group",
                    aria_label: "Chapter timeline",
                    class: "scrollbar-hidden mt-3 flex overflow-x-auto divide-x divide-border border-t border-border",
                    for (idx, chapter) in entry.chapters.iter().enumerate() {
                        {
                            let (start, end) = chapter_bounds(&entry.chapters, idx, total);
                            let fill_pct = if idx < current {
                                100.0
                            } else if idx == current {
                                ((now - start) / (end - start)).clamp(0.0, 1.0) * 100.0
                            } else {
                                0.0
                            };
                            let bar_tone = if idx == current {
                                "bg-text"
                            } else {
                                "bg-text/25"
                            };
                            let vid = format!("player-video-{}", entry.slug);
                            let ch_title = t_or(
                                &format!("demo-{}-c{}-title", entry.slug, idx + 1),
                                &chapter.title,
                            );
                            let ch_detail = t_or(
                                &format!("demo-{}-c{}-detail", entry.slug, idx + 1),
                                &chapter.detail,
                            );
                            rsx! {
                                button {
                                    r#type: "button",
                                    aria_pressed: if idx == current { "true" } else { "false" },
                                    class: if idx == current {
                                        "relative flex min-w-[12.5rem] flex-1 cursor-pointer flex-col gap-1 bg-text/[0.045] px-4 py-3.5 text-left transition-colors duration-150 focus:outline-none focus-visible:ring-1 focus-visible:ring-inset focus-visible:ring-text/40"
                                    } else {
                                        "relative flex min-w-[12.5rem] flex-1 cursor-pointer flex-col gap-1 px-4 py-3.5 text-left transition-colors duration-150 hover:bg-text/[0.025] focus:outline-none focus-visible:ring-1 focus-visible:ring-inset focus-visible:ring-text/40"
                                    },
                                    onclick: move |_| {
                                        user_activated.set(true);
                                        current_time.set(start);
                                        if mounted {
                                            seek_to(&vid, start, true);
                                        } else {
                                            pending_seek.set(Some(start));
                                        }
                                    },
                                    if fill_pct > 0.0 {
                                        span {
                                            aria_hidden: "true",
                                            class: "pointer-events-none absolute left-0 top-0 h-[2px] will-change-[width] {bar_tone}",
                                            style: "width: {fill_pct:.2}%",
                                        }
                                    }
                                    div { class: "flex items-center justify-between gap-2 font-mono text-[11px]",
                                        span { class: if idx == current { "text-text" } else { "text-text-faint" },
                                            "0{idx + 1}"
                                        }
                                        span { class: "text-text-faint", "{format_timecode(start)}" }
                                    }
                                    p { class: if idx == current { "text-sm font-medium text-text" } else { "text-sm font-medium text-text-muted" },
                                        "{ch_title}"
                                    }
                                    p { class: "text-xs leading-relaxed text-text-muted",
                                        "{ch_detail}"
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_timecodes_and_computes_chapter_progress() {
        assert_eq!(format_timecode(0.0), "0:00");
        assert_eq!(format_timecode(5.8), "0:05");
        assert_eq!(format_timecode(75.2), "1:15");

        let chapters = vec![
            DemoChapter {
                start_sec: 0.0,
                title: "Start".into(),
                detail: String::new(),
            },
            DemoChapter {
                start_sec: 6.0,
                title: "Edit".into(),
                detail: String::new(),
            },
            DemoChapter {
                start_sec: 14.0,
                title: "Ship".into(),
                detail: String::new(),
            },
        ];
        assert_eq!(active_chapter_index(&chapters, 0.0), 0);
        assert_eq!(active_chapter_index(&chapters, 6.0), 1);
        assert_eq!(active_chapter_index(&chapters, 15.5), 2);
        assert_eq!(chapter_bounds(&chapters, 1, 21.0), (6.0, 14.0));
        assert_eq!(chapter_bounds(&chapters, 2, 21.0), (14.0, 21.0));
    }
}
