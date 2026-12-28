use dioxus::prelude::*;
use vmux_api::command_bar::OpenRequest;
use vmux_api::deep_link::DeepLinkIntent;
use vmux_contract::event::FileLine;
use vmux_markdown::{MAP_VIEWPORT_HEIGHT, MAP_VIEWPORT_WIDTH, MapStop, MapViewport, MarkdownUrl};
use vmux_ui::hooks::send;
use vmux_ui::i18n::{TranslationValue, translate, translate_with};
use vmux_ui::icon::{LineIcon, LineIconView};

use super::note_data::NotePlainCodeBlock;

struct CalendarEntry {
    date: String,
    time: Option<String>,
    title: String,
    detail: Option<String>,
    url: Option<String>,
}

impl CalendarEntry {
    fn looks_like_time(raw: &str) -> bool {
        let lower = raw.trim().to_ascii_lowercase();
        matches!(lower.as_str(), "all day" | "all-day")
            || (lower.contains(':') && lower.chars().any(|c| c.is_ascii_digit()))
    }

    fn extract_url(raw: &str) -> (Option<String>, Option<String>) {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return (None, None);
        }
        if trimmed.starts_with("vmux://") {
            return (
                None,
                DeepLinkIntent::parse(trimmed, "vmux")
                    .is_ok()
                    .then(|| trimmed.to_string()),
            );
        }
        if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
            return (
                None,
                MarkdownUrl(trimmed).sanitize_link().map(str::to_string),
            );
        }
        (Some(trimmed.to_string()), None)
    }

    fn parse(line: &str) -> Option<Self> {
        let trimmed = line.trim().trim_start_matches(['-', '*', '•']).trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            return None;
        }
        let parts: Vec<&str> = trimmed.split('|').map(str::trim).collect();
        let (date, time, title, extras): (String, Option<String>, &str, &[&str]) =
            match parts.as_slice() {
                [date, time, title, _, ..] => (
                    (*date).to_string(),
                    (!time.is_empty()).then(|| (*time).to_string()),
                    *title,
                    &parts[3..],
                ),
                [a, b, c] if Self::looks_like_time(b) => {
                    ((*a).to_string(), Some((*b).to_string()), *c, &[])
                }
                [a, b, c] => ((*a).to_string(), None, *b, std::slice::from_ref(c)),
                [a, b] => match a.split_once(' ') {
                    Some((left, right)) if Self::looks_like_time(right) => (
                        left.trim().to_string(),
                        Some(right.trim().to_string()),
                        *b,
                        &[],
                    ),
                    _ => ((*a).to_string(), None, *b, &[]),
                },
                _ => return None,
            };
        if date.is_empty() || title.is_empty() {
            return None;
        }
        let mut detail_parts = Vec::new();
        let mut url = None;
        for item in extras {
            let (piece, parsed_url) = Self::extract_url(item);
            if let Some(found) = parsed_url {
                url = Some(found);
            } else if let Some(text) = piece {
                detail_parts.push(text);
            }
        }
        Some(Self {
            date,
            time,
            title: title.to_string(),
            detail: (!detail_parts.is_empty()).then(|| detail_parts.join(" · ")),
            url,
        })
    }
}

#[component]
pub(super) fn NoteMapBlock(lines: Vec<FileLine>, class: String) -> Element {
    let mut stops = Vec::new();
    for line in &lines {
        let text: String = line.spans.iter().map(|span| span.text.as_str()).collect();
        if let Some(stop) = MapStop::parse(&text) {
            stops.push(stop);
        }
    }
    if stops.is_empty() {
        return rsx! { NotePlainCodeBlock { lines, class } };
    }
    let viewport = MapViewport::fit(&stops, MAP_VIEWPORT_WIDTH, MAP_VIEWPORT_HEIGHT);
    let stop_count = stops.len();

    rsx! {
        div { class: "{class} my-5 overflow-hidden rounded-xl border border-border/70 bg-card/55",
            div { class: "flex items-center justify-between border-b border-border/50 px-3 py-1.5 text-[11px] font-medium text-muted-foreground",
                div { class: "flex items-center gap-1.5 text-foreground",
                    LineIconView { icon: LineIcon::Globe, class: "size-3.5 text-muted-foreground".to_string() }
                    span { {translate("knowledge-map-title")} }
                }
                span { class: "tabular-nums",
                    {translate_with("common-items", &[("count", TranslationValue::Number(stop_count as i64))])}
                }
            }
            if let Some(viewport) = viewport {
                {
                    let polyline_points = viewport.polyline_points();
                    let view_box = format!("0 0 {:.0} {:.0}", viewport.width, viewport.height);
                    rsx! {
                        div {
                            class: "relative w-full aspect-[560/220] overflow-hidden border-b border-border/40 bg-foreground/[0.025]",
                            div {
                                class: "pointer-events-none absolute inset-0",
                                "aria-hidden": "true",
                                for (t_idx, tile) in viewport.tiles.iter().enumerate() {
                                    {
                                        let pos = format!(
                                            "left:{:.3}%;top:{:.3}%;width:{:.3}%;height:{:.3}%;",
                                            tile.left_pct, tile.top_pct, tile.width_pct, tile.height_pct
                                        );
                                        rsx! {
                                            img {
                                                key: "tile-{t_idx}",
                                                class: "absolute max-w-none select-none dark:hidden",
                                                style: "{pos}",
                                                src: "{tile.light_url}",
                                                alt: "",
                                                loading: "lazy",
                                                decoding: "async",
                                            }
                                            img {
                                                class: "absolute hidden max-w-none select-none dark:block dark:invert dark:hue-rotate-180 dark:brightness-90 dark:contrast-90",
                                                style: "{pos}",
                                                src: "{tile.dark_url}",
                                                alt: "",
                                                loading: "lazy",
                                                decoding: "async",
                                            }
                                        }
                                    }
                                }
                            }
                            svg {
                                view_box: "{view_box}",
                                preserve_aspect_ratio: "none",
                                class: "relative z-10 h-full w-full",
                                line { x1: "0", y1: "55", x2: "560", y2: "55", class: "stroke-border/25", stroke_width: "1", stroke_dasharray: "3 3" }
                                line { x1: "0", y1: "110", x2: "560", y2: "110", class: "stroke-border/25", stroke_width: "1", stroke_dasharray: "3 3" }
                                line { x1: "0", y1: "165", x2: "560", y2: "165", class: "stroke-border/25", stroke_width: "1", stroke_dasharray: "3 3" }
                                line { x1: "140", y1: "0", x2: "140", y2: "220", class: "stroke-border/25", stroke_width: "1", stroke_dasharray: "3 3" }
                                line { x1: "280", y1: "0", x2: "280", y2: "220", class: "stroke-border/25", stroke_width: "1", stroke_dasharray: "3 3" }
                                line { x1: "420", y1: "0", x2: "420", y2: "220", class: "stroke-border/25", stroke_width: "1", stroke_dasharray: "3 3" }
                                if viewport.pins.len() > 1 {
                                    polyline {
                                        points: "{polyline_points}",
                                        fill: "none",
                                        class: "stroke-background/85",
                                        stroke_width: "4.5",
                                        stroke_linecap: "round",
                                        stroke_linejoin: "round",
                                    }
                                    polyline {
                                        points: "{polyline_points}",
                                        fill: "none",
                                        class: "stroke-foreground/80",
                                        stroke_width: "2.2",
                                        stroke_linecap: "round",
                                        stroke_linejoin: "round",
                                    }
                                }
                                for pin in viewport.pins.iter() {
                                    g { key: "pin-{pin.number}",
                                        circle {
                                            cx: "{pin.x:.1}",
                                            cy: "{pin.y:.1}",
                                            r: "10",
                                            class: "fill-foreground stroke-background",
                                            stroke_width: "2",
                                        }
                                        text {
                                            x: "{pin.x:.1}",
                                            y: "{pin.y + 3.4:.1}",
                                            text_anchor: "middle",
                                            class: "fill-background font-mono text-[9.5px] font-semibold",
                                            "{pin.number}"
                                        }
                                    }
                                }
                            }
                            span {
                                class: "pointer-events-none absolute right-2 bottom-1.5 z-20 rounded bg-background/80 px-1.5 py-0.5 text-[9px] text-muted-foreground backdrop-blur-[2px]",
                                "© OpenStreetMap"
                            }
                        }
                    }
                }
            }
            div { class: "divide-y divide-border/40",
                for (idx, stop) in stops.into_iter().enumerate() {
                    {
                        let target_url = stop.open_url();
                        let coords_text = stop
                            .coords
                            .map(|(lat, lon)| format!("{lat:.4}, {lon:.4}"));
                        rsx! {
                            div { key: "stop-{idx}", class: "flex items-center justify-between gap-2 px-3 py-2 text-xs hover:bg-foreground/[0.025]",
                                div { class: "flex min-w-0 items-center gap-2",
                                    span { class: "flex h-5 w-5 shrink-0 items-center justify-center rounded-full bg-foreground/[0.08] font-mono text-[10px] font-semibold tabular-nums text-foreground",
                                        "{idx + 1}"
                                    }
                                    if let Some(day) = stop.day {
                                        span { class: "shrink-0 rounded border border-border/60 bg-foreground/[0.04] px-1.5 py-0.5 text-[10px] font-medium text-muted-foreground",
                                            "{day}"
                                        }
                                    }
                                    div { class: "min-w-0",
                                        div { class: "truncate font-medium text-foreground", "{stop.name}" }
                                        if let Some(note) = stop.note {
                                            div { class: "truncate text-[11px] text-muted-foreground", "{note}" }
                                        }
                                    }
                                }
                                div { class: "flex shrink-0 items-center gap-2",
                                    if let Some(coords) = coords_text {
                                        span { class: "hidden font-mono text-[10px] tabular-nums text-muted-foreground sm:inline", "{coords}" }
                                    }
                                    button {
                                        r#type: "button",
                                        title: translate("knowledge-map-open"),
                                        class: "inline-flex h-6 items-center gap-1 rounded border border-border/60 bg-background px-2 text-[11px] text-muted-foreground hover:bg-foreground/[0.06] hover:text-foreground",
                                        onclick: move |_| {
                                            let _ = send(&OpenRequest {
                                                value: target_url.clone(),
                                                open: None,
                                            });
                                        },
                                        LineIconView { icon: LineIcon::ExternalLink, class: "size-3".to_string() }
                                        span { {translate("knowledge-map-open")} }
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

#[component]
pub(super) fn NoteCalendarBlock(lines: Vec<FileLine>, class: String) -> Element {
    let mut entries = Vec::new();
    for line in &lines {
        let text: String = line.spans.iter().map(|span| span.text.as_str()).collect();
        if let Some(entry) = CalendarEntry::parse(&text) {
            entries.push(entry);
        }
    }
    if entries.is_empty() {
        return rsx! { NotePlainCodeBlock { lines, class } };
    }
    let total = entries.len();
    let mut groups: Vec<(String, Vec<CalendarEntry>)> = Vec::new();
    for entry in entries {
        if let Some((_, items)) = groups.iter_mut().find(|(date, _)| *date == entry.date) {
            items.push(entry);
        } else {
            let date = entry.date.clone();
            groups.push((date, vec![entry]));
        }
    }

    rsx! {
        div { class: "{class} my-5 overflow-hidden rounded-xl border border-border/70 bg-card/55",
            div { class: "flex items-center justify-between border-b border-border/50 px-3 py-1.5 text-[11px] font-medium text-muted-foreground",
                div { class: "flex items-center gap-1.5 text-foreground",
                    LineIconView { icon: LineIcon::Clock, class: "size-3.5 text-muted-foreground".to_string() }
                    span { {translate("knowledge-calendar-title")} }
                }
                span { class: "tabular-nums",
                    {translate_with("common-items", &[("count", TranslationValue::Number(total as i64))])}
                }
            }
            div { class: "flex flex-wrap gap-1.5 border-b border-border/40 bg-foreground/[0.02] px-3 py-2",
                for (g_idx, (date, items)) in groups.iter().enumerate() {
                    span {
                        key: "chip-{g_idx}",
                        class: "inline-flex items-center gap-1 rounded-full border border-border/60 bg-background/80 px-2 py-0.5 text-[11px] text-foreground",
                        span { class: "font-medium", "{date}" }
                        span { class: "font-mono text-[10px] tabular-nums text-muted-foreground", "({items.len()})" }
                    }
                }
            }
            div { class: "divide-y divide-border/40",
                for (g_idx, (date, items)) in groups.into_iter().enumerate() {
                    div { key: "day-{g_idx}", class: "px-3 py-2",
                        div { class: "mb-1.5 text-[11px] font-semibold text-muted-foreground", "{date}" }
                        div { class: "flex flex-col gap-1.5",
                            for (e_idx, item) in items.into_iter().enumerate() {
                                div { key: "evt-{g_idx}-{e_idx}", class: "flex items-center justify-between gap-2 rounded-lg bg-foreground/[0.025] px-2.5 py-1.5 text-xs",
                                    div { class: "flex min-w-0 items-center gap-2",
                                        if let Some(time) = item.time {
                                            span { class: "shrink-0 rounded border border-border/60 bg-background px-1.5 py-0.5 font-mono text-[10px] tabular-nums text-muted-foreground",
                                                "{time}"
                                            }
                                        }
                                        div { class: "min-w-0",
                                            div { class: "truncate font-medium text-foreground", "{item.title}" }
                                            if let Some(detail) = item.detail {
                                                div { class: "truncate text-[11px] text-muted-foreground", "{detail}" }
                                            }
                                        }
                                    }
                                    if let Some(target_url) = item.url {
                                        button {
                                            r#type: "button",
                                            title: "{target_url}",
                                            class: "inline-flex h-6 shrink-0 items-center gap-1 rounded border border-border/60 bg-background px-2 text-[11px] text-muted-foreground hover:bg-foreground/[0.06] hover:text-foreground",
                                            onclick: move |_| {
                                                let _ = send(&OpenRequest {
                                                    value: target_url.clone(),
                                                    open: None,
                                                });
                                            },
                                            LineIconView { icon: LineIcon::ExternalLink, class: "size-3".to_string() }
                                            span { {translate("knowledge-calendar-open")} }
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
    use dioxus::core::VirtualDom;
    use vmux_contract::event::{FoldGutter, StyledSpan};

    fn file_lines(items: &[&str]) -> Vec<FileLine> {
        items
            .iter()
            .enumerate()
            .map(|(index, text)| FileLine {
                line_no: index as u32 + 1,
                fold: FoldGutter::None,
                spans: vec![StyledSpan {
                    text: (*text).to_string(),
                    fg: [0, 0, 0],
                    bold: false,
                    italic: false,
                }],
                indent_levels: 0,
            })
            .collect()
    }

    #[test]
    fn map_stop_parses_day_coordinates_and_notes() {
        let full = MapStop::parse("Day 1 | Alfama | 38.7117, -9.1303 | Tram 28 walk").unwrap();
        assert_eq!(full.day.as_deref(), Some("Day 1"));
        assert_eq!(full.name, "Alfama");
        assert_eq!(full.coords, Some((38.7117, -9.1303)));
        assert_eq!(full.note.as_deref(), Some("Tram 28 walk"));
        assert!(full.open_url().contains("mlat=38.71170&mlon=-9.13030"));

        let colon = MapStop::parse("Belém Tower: 38.6916, -9.2160").unwrap();
        assert_eq!(colon.name, "Belém Tower");
        assert_eq!(colon.coords, Some((38.6916, -9.2160)));

        let named_only = MapStop::parse("Day 2 | Sintra | Pena Palace").unwrap();
        assert_eq!(named_only.day.as_deref(), Some("Day 2"));
        assert_eq!(named_only.name, "Sintra");
        assert!(named_only.coords.is_none());
        assert!(
            named_only
                .open_url()
                .contains("openstreetmap.org/search?query=Sintra")
        );
    }

    #[test]
    fn calendar_entry_parses_dates_times_and_urls() {
        let entry = CalendarEntry::parse(
            "2026-06-12 | 18:45-20:20 | TAP ORY->LIS | Terminal 1 | https://www.flightsfrom.com/ORY-LIS",
        )
        .unwrap();
        assert_eq!(entry.date, "2026-06-12");
        assert_eq!(entry.time.as_deref(), Some("18:45-20:20"));
        assert_eq!(entry.title, "TAP ORY->LIS");
        assert_eq!(entry.detail.as_deref(), Some("Terminal 1"));
        assert_eq!(
            entry.url.as_deref(),
            Some("https://www.flightsfrom.com/ORY-LIS")
        );

        let split_dt = CalendarEntry::parse("2026-06-13 09:30 | Hotel breakfast").unwrap();
        assert_eq!(split_dt.date, "2026-06-13");
        assert_eq!(split_dt.time.as_deref(), Some("09:30"));
        assert_eq!(split_dt.title, "Hotel breakfast");

        let vmux_link = CalendarEntry::parse("2026-06-14 | 10:00 | Debug | vmux://debug/").unwrap();
        assert_eq!(vmux_link.url.as_deref(), Some("vmux://debug/"));

        let bad_vmux =
            CalendarEntry::parse("2026-06-14 | 10:00 | Bad | vmux://exec?cmd=rm").unwrap();
        assert_eq!(bad_vmux.url, None);
    }

    #[test]
    fn renders_interactive_map_and_calendar_blocks() {
        let mut map_dom = VirtualDom::new_with_props(
            NoteMapBlock,
            NoteMapBlockProps {
                lines: file_lines(&[
                    "Day 1 | Alfama | 38.7117, -9.1303 | Tram 28 walk",
                    "Day 2 | Belém Tower | 38.6916, -9.2160 | Riverfront",
                ]),
                class: String::new(),
            },
        );
        map_dom.rebuild_in_place();
        let map_html = dioxus_ssr::render(&map_dom);
        assert!(map_html.contains("vmux://map/tiles/light/"));
        assert!(map_html.contains("vmux://map/tiles/dark/"));
        assert!(map_html.contains("<svg"));
        assert!(map_html.contains("<polyline"));
        assert!(map_html.contains("Alfama"));
        assert!(map_html.contains("Belém Tower"));

        let mut cal_dom = VirtualDom::new_with_props(
            NoteCalendarBlock,
            NoteCalendarBlockProps {
                lines: file_lines(&[
                    "2026-06-12 | 18:45-20:20 | TAP ORY->LIS | Terminal 1 | https://www.flightsfrom.com/ORY-LIS",
                    "2026-06-13 | 09:30 | Alfama Walk | Tram 28",
                ]),
                class: String::new(),
            },
        );
        cal_dom.rebuild_in_place();
        let cal_html = dioxus_ssr::render(&cal_dom);
        assert!(cal_html.contains("2026-06-12"));
        assert!(cal_html.contains("18:45-20:20"));
        assert!(cal_html.contains("TAP ORY"));
        assert!(cal_html.contains("Alfama Walk"));
        assert!(cal_html.contains("<button"));
    }
}
