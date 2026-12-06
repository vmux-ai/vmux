use dioxus::prelude::*;

use crate::demos::{DemoChapter, DemoEntry};
use crate::video_hooks::{
    seek_to, set_muted, set_rate, toggle_play, use_player_sync, use_viewport_activation,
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
) -> Element {
    let container_id = format!("player-shell-{}", entry.slug);
    let video_id = format!("player-video-{}", entry.slug);
    let video_src = entry.video_url(&media_base_url);
    let poster_src = entry.poster_url(&media_base_url);

    let in_viewport = use_signal(|| always_mounted);
    let mut user_activated = use_signal(|| always_mounted);
    let mut current_time = use_signal(|| 0.0f64);
    let duration = use_signal(|| entry.duration_sec.max(1.0));
    let mut playing = use_signal(|| false);
    let mut rate_idx = use_signal(|| 0usize);
    let mut muted = use_signal(|| true);
    let mut pending_seek = use_signal(|| Option::<f64>::None);

    if !always_mounted {
        use_viewport_activation(container_id.clone(), in_viewport);
    }

    let mounted = always_mounted || in_viewport() || user_activated();
    use_player_sync(video_id.clone(), mounted, current_time, duration, playing);

    let video_id_seek = video_id.clone();
    use_effect(move || {
        if mounted && let Some(target) = pending_seek() {
            seek_to(&video_id_seek, target, true);
            pending_seek.set(None);
        }
    });

    let total = duration().max(entry.duration_sec).max(1.0);
    let now = current_time().clamp(0.0, total);
    let current = active_chapter_index(&entry.chapters, now);
    let current_rate = PLAYBACK_RATES[rate_idx() % PLAYBACK_RATES.len()];
    let active_title = entry
        .chapters
        .get(current)
        .map(|chapter| chapter.title.as_str())
        .unwrap_or("");

    let video_id_key = video_id.clone();
    let video_id_prev = video_id.clone();
    let video_id_play = video_id.clone();
    let video_id_next = video_id.clone();
    let video_id_rate = video_id.clone();
    let video_id_mute = video_id.clone();

    rsx! {
        div {
            id: "{container_id}",
            tabindex: "0",
            aria_label: "{entry.title} chaptered demo video",
            class: "overflow-hidden rounded-xl border border-border-strong bg-surface focus:outline-none focus-visible:ring-1 focus-visible:ring-text/40",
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
                _ => {}
            },

            div { class: "relative aspect-[16/10] w-full bg-black",
                if mounted {
                    video {
                        id: "{video_id}",
                        class: "block h-full w-full bg-black object-contain",
                        src: "{video_src}",
                        poster: "{poster_src}",
                        autoplay: true,
                        muted: muted(),
                        r#loop: true,
                        playsinline: true,
                        preload: "metadata",
                        aria_label: "{entry.alt}",
                        onclick: move |_| toggle_play(&video_id),
                    }
                } else {
                    button {
                        r#type: "button",
                        class: "group relative block h-full w-full cursor-pointer border-0 bg-bg p-0 text-left",
                        onclick: move |_| {
                            user_activated.set(true);
                            playing.set(true);
                        },
                        img {
                            src: "{poster_src}",
                            alt: "{entry.alt}",
                            loading: "lazy",
                            class: "block h-full w-full object-cover opacity-90 transition-opacity duration-200 group-hover:opacity-100",
                        }
                        span { class: "absolute inset-0 flex items-center justify-center bg-black/25 transition-colors duration-200 group-hover:bg-black/15",
                            span { class: "inline-flex items-center gap-2 rounded-full border border-white/20 bg-bg/85 px-4 py-2 text-xs font-medium text-text shadow-lg backdrop-blur-md",
                                "▶ Play demo · {format_timecode(total)}"
                            }
                        }
                    }
                }
            }

            div { class: "border-t border-border bg-code-bg/75 px-4 py-3",
                div {
                    class: "flex items-center gap-1",
                    role: "group",
                    aria_label: "Chapter timeline",
                    for (idx, chapter) in entry.chapters.iter().enumerate() {
                        {
                            let (start, end) = chapter_bounds(&entry.chapters, idx, total);
                            let weight = ((end - start) / total).max(0.05);
                            let fill = if now >= end {
                                100.0
                            } else if now <= start {
                                0.0
                            } else {
                                ((now - start) / (end - start)).clamp(0.0, 1.0) * 100.0
                            };
                            let vid = format!("player-video-{}", entry.slug);
                            let title = chapter.title.clone();
                            let tc = format_timecode(start);
                            rsx! {
                                button {
                                    r#type: "button",
                                    title: "{tc} · {title}",
                                    aria_label: "Jump to chapter {idx + 1}: {title} ({tc})",
                                    class: "group relative h-2.5 cursor-pointer overflow-hidden rounded-full bg-white/[0.1] transition-colors hover:bg-white/[0.18] focus:outline-none focus-visible:ring-1 focus-visible:ring-text/60",
                                    style: "flex: {weight:.4} 1 0%",
                                    onclick: move |_| {
                                        user_activated.set(true);
                                        current_time.set(start);
                                        if mounted {
                                            seek_to(&vid, start, true);
                                        } else {
                                            pending_seek.set(Some(start));
                                        }
                                    },
                                    span {
                                        aria_hidden: "true",
                                        class: "pointer-events-none block h-full rounded-full bg-text/85 transition-[width] duration-150",
                                        style: "width: {fill:.1}%",
                                    }
                                }
                            }
                        }
                    }
                }

                div { class: "mt-2.5 flex flex-wrap items-center justify-between gap-2 font-mono text-[11px] text-text-muted",
                    div { class: "flex items-center gap-1.5",
                        button {
                            r#type: "button",
                            aria_label: "Previous chapter",
                            class: "rounded-md border border-border bg-surface/70 px-2 py-0.5 text-text-muted hover:border-border-strong hover:text-text",
                            onclick: move |_| {
                                let prev = current.saturating_sub(1);
                                let target = entry.chapters.get(prev).map(|c| c.start_sec).unwrap_or(0.0);
                                user_activated.set(true);
                                current_time.set(target);
                                if mounted {
                                    seek_to(&video_id_prev, target, true);
                                } else {
                                    pending_seek.set(Some(target));
                                }
                            },
                            "⏮"
                        }
                        button {
                            r#type: "button",
                            aria_label: if playing() { "Pause" } else { "Play" },
                            class: "rounded-md border border-border bg-surface/70 px-2.5 py-0.5 text-text hover:border-border-strong",
                            onclick: move |_| {
                                user_activated.set(true);
                                if mounted {
                                    toggle_play(&video_id_play);
                                }
                            },
                            if playing() { "Pause" } else { "Play" }
                        }
                        button {
                            r#type: "button",
                            aria_label: "Next chapter",
                            class: "rounded-md border border-border bg-surface/70 px-2 py-0.5 text-text-muted hover:border-border-strong hover:text-text",
                            onclick: move |_| {
                                let next = (current + 1).min(entry.chapters.len().saturating_sub(1));
                                let target = entry.chapters.get(next).map(|c| c.start_sec).unwrap_or(0.0);
                                user_activated.set(true);
                                current_time.set(target);
                                if mounted {
                                    seek_to(&video_id_next, target, true);
                                } else {
                                    pending_seek.set(Some(target));
                                }
                            },
                            "⏭"
                        }
                        span { class: "ml-1 text-text",
                            "{format_timecode(now)} / {format_timecode(total)}"
                        }
                    }

                    div { class: "flex items-center gap-2",
                        span { class: "hidden truncate text-text-faint sm:inline",
                            "{active_title}"
                        }
                        button {
                            r#type: "button",
                            aria_label: "Change playback speed",
                            class: "rounded-md border border-border bg-surface/70 px-2 py-0.5 text-text-muted hover:border-border-strong hover:text-text",
                            onclick: move |_| {
                                let next_idx = (rate_idx() + 1) % PLAYBACK_RATES.len();
                                rate_idx.set(next_idx);
                                if mounted {
                                    set_rate(&video_id_rate, PLAYBACK_RATES[next_idx]);
                                }
                            },
                            "{current_rate}x"
                        }
                        button {
                            r#type: "button",
                            aria_label: if muted() { "Unmute" } else { "Mute" },
                            class: "rounded-md border border-border bg-surface/70 px-2 py-0.5 text-text-muted hover:border-border-strong hover:text-text",
                            onclick: move |_| {
                                let next = !muted();
                                muted.set(next);
                                if mounted {
                                    set_muted(&video_id_mute, next);
                                }
                            },
                            if muted() { "Muted" } else { "Sound" }
                        }
                    }
                }
            }

            div { class: "scrollbar-hidden flex overflow-x-auto divide-x divide-border border-t border-border",
                for (idx, chapter) in entry.chapters.iter().enumerate() {
                    {
                        let (start, end) = chapter_bounds(&entry.chapters, idx, total);
                        let progress_pct = if idx == current {
                            ((now - start) / (end - start)).clamp(0.0, 1.0) * 100.0
                        } else {
                            0.0
                        };
                        let vid = format!("player-video-{}", entry.slug);
                        rsx! {
                            button {
                                r#type: "button",
                                aria_pressed: if idx == current { "true" } else { "false" },
                                class: if idx == current {
                                    "relative flex min-w-[12.5rem] flex-1 cursor-pointer flex-col gap-1 bg-white/[0.045] px-4 py-3.5 text-left transition-colors duration-150 focus:outline-none focus-visible:ring-1 focus-visible:ring-inset focus-visible:ring-text/40"
                                } else {
                                    "relative flex min-w-[12.5rem] flex-1 cursor-pointer flex-col gap-1 px-4 py-3.5 text-left transition-colors duration-150 hover:bg-white/[0.025] focus:outline-none focus-visible:ring-1 focus-visible:ring-inset focus-visible:ring-text/40"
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
                                if idx == current {
                                    span {
                                        aria_hidden: "true",
                                        class: "pointer-events-none absolute left-0 top-0 h-[2px] bg-text/75 transition-[width] duration-150",
                                        style: "width: {progress_pct:.1}%",
                                    }
                                }
                                div { class: "flex items-center justify-between gap-2 font-mono text-[11px]",
                                    span { class: if idx == current { "text-text" } else { "text-text-faint" },
                                        "0{idx + 1}"
                                    }
                                    span { class: "text-text-faint", "{format_timecode(start)}" }
                                }
                                p { class: if idx == current { "text-sm font-medium text-text" } else { "text-sm font-medium text-text-muted" },
                                    "{chapter.title}"
                                }
                                p { class: "text-xs leading-relaxed text-text-muted",
                                    "{chapter.detail}"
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
