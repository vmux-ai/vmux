use dioxus::prelude::*;
use vmux_api::command_bar::OpenRequest;
use vmux_api::deep_link::DeepLinkIntent;
use vmux_ecs::event::FileLine;
use vmux_markdown::MarkdownUrl;
use vmux_ui::hooks::send;
use vmux_ui::i18n::{TranslationValue, translate, translate_with};
use vmux_ui::icon::{LineIcon, LineIconView};

use super::note_data::NotePlainCodeBlock;

struct MapStop {
    day: Option<String>,
    name: String,
    coords: Option<(f64, f64)>,
    note: Option<String>,
}

impl MapStop {
    fn parse_coords(raw: &str) -> Option<(f64, f64)> {
        let trimmed = raw
            .trim()
            .trim_matches(|ch| matches!(ch, '(' | ')' | '[' | ']'));
        let (lat_s, lon_s) = trimmed.split_once(',')?;
        let (lat, lon) = (
            lat_s.trim().parse::<f64>().ok()?,
            lon_s.trim().parse::<f64>().ok()?,
        );
        let valid = lat.is_finite()
            && lon.is_finite()
            && (-90.0..=90.0).contains(&lat)
            && (-180.0..=180.0).contains(&lon);
        valid.then_some((lat, lon))
    }

    fn parse(line: &str) -> Option<Self> {
        let trimmed = line.trim().trim_start_matches(['-', '*', '•']).trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            return None;
        }
        let non_empty = |s: &str| (!s.is_empty()).then(|| s.to_string());
        let parts: Vec<&str> = trimmed.split('|').map(str::trim).collect();
        let (day, name, coords, note) = match parts.as_slice() {
            [day, name, third, fourth, rest @ ..] => {
                let coords = Self::parse_coords(third);
                let tail: Vec<&str> = if coords.is_some() {
                    std::iter::once(*fourth)
                        .chain(rest.iter().copied())
                        .filter(|p| !p.is_empty())
                        .collect()
                } else {
                    [*third, *fourth]
                        .into_iter()
                        .chain(rest.iter().copied())
                        .filter(|p| !p.is_empty())
                        .collect()
                };
                (non_empty(day), *name, coords, non_empty(&tail.join(" · ")))
            }
            [a, b, c] => match (Self::parse_coords(b), Self::parse_coords(c)) {
                (Some(coords), _) => (None, *a, Some(coords), non_empty(c)),
                (None, Some(coords)) => (non_empty(a), *b, Some(coords), None),
                (None, None) => (non_empty(a), *b, None, non_empty(c)),
            },
            [a, b] => match Self::parse_coords(b) {
                Some(coords) => (None, *a, Some(coords), None),
                None => (None, *a, None, non_empty(b)),
            },
            [single] => match single.split_once(':') {
                Some((name, right)) if Self::parse_coords(right).is_some() => {
                    (None, name.trim(), Self::parse_coords(right), None)
                }
                _ => (None, *single, None, None),
            },
            [] => return None,
        };
        if name.is_empty() {
            return None;
        }
        Some(Self {
            day,
            name: name.to_string(),
            coords,
            note,
        })
    }

    fn open_url(&self) -> String {
        if let Some((lat, lon)) = self.coords {
            return format!(
                "https://www.openstreetmap.org/?mlat={lat:.5}&mlon={lon:.5}#map=15/{lat:.5}/{lon:.5}"
            );
        }
        let encoded: String = url::form_urlencoded::byte_serialize(self.name.as_bytes()).collect();
        format!("https://www.openstreetmap.org/search?query={encoded}")
    }
}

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
                DeepLinkIntent::parse(trimmed)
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
    let plotted: Vec<(usize, f64, f64)> = stops
        .iter()
        .enumerate()
        .filter_map(|(idx, stop)| stop.coords.map(|(lat, lon)| (idx + 1, lat, lon)))
        .collect();
    let projected: Vec<(usize, f64, f64)> = if plotted.is_empty() {
        Vec::new()
    } else {
        let min_lat = plotted.iter().map(|p| p.1).fold(f64::INFINITY, f64::min);
        let max_lat = plotted
            .iter()
            .map(|p| p.1)
            .fold(f64::NEG_INFINITY, f64::max);
        let min_lon = plotted.iter().map(|p| p.2).fold(f64::INFINITY, f64::min);
        let max_lon = plotted
            .iter()
            .map(|p| p.2)
            .fold(f64::NEG_INFINITY, f64::max);
        let lat_span = (max_lat - min_lat).max(0.005);
        let lon_span = (max_lon - min_lon).max(0.005);
        let mut points = Vec::with_capacity(plotted.len());
        for (idx, lat, lon) in &plotted {
            let x = if plotted.len() == 1 {
                180.0
            } else {
                32.0 + ((*lon - min_lon) / lon_span) * 296.0
            };
            let y = if plotted.len() == 1 {
                66.0
            } else {
                108.0 - ((*lat - min_lat) / lat_span) * 84.0
            };
            points.push((*idx, x, y));
        }
        points
    };
    let polyline_points: String = projected
        .iter()
        .map(|(_, x, y)| format!("{x:.1},{y:.1}"))
        .collect::<Vec<_>>()
        .join(" ");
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
            if !projected.is_empty() {
                div { class: "border-b border-border/40 bg-foreground/[0.02] px-3 py-2",
                    svg {
                        view_box: "0 0 360 132",
                        class: "h-32 w-full",
                        line { x1: "0", y1: "33", x2: "360", y2: "33", class: "stroke-border/40", stroke_width: "1", stroke_dasharray: "3 3" }
                        line { x1: "0", y1: "66", x2: "360", y2: "66", class: "stroke-border/40", stroke_width: "1", stroke_dasharray: "3 3" }
                        line { x1: "0", y1: "99", x2: "360", y2: "99", class: "stroke-border/40", stroke_width: "1", stroke_dasharray: "3 3" }
                        line { x1: "90", y1: "0", x2: "90", y2: "132", class: "stroke-border/40", stroke_width: "1", stroke_dasharray: "3 3" }
                        line { x1: "180", y1: "0", x2: "180", y2: "132", class: "stroke-border/40", stroke_width: "1", stroke_dasharray: "3 3" }
                        line { x1: "270", y1: "0", x2: "270", y2: "132", class: "stroke-border/40", stroke_width: "1", stroke_dasharray: "3 3" }
                        if projected.len() > 1 {
                            polyline {
                                points: "{polyline_points}",
                                fill: "none",
                                class: "stroke-foreground/65",
                                stroke_width: "2",
                                stroke_linecap: "round",
                                stroke_linejoin: "round",
                            }
                        }
                        for (num, x, y) in projected.iter() {
                            g { key: "pin-{num}",
                                circle {
                                    cx: "{x:.1}",
                                    cy: "{y:.1}",
                                    r: "9",
                                    class: "fill-foreground stroke-background",
                                    stroke_width: "2",
                                }
                                text {
                                    x: "{x:.1}",
                                    y: "{y + 3.2:.1}",
                                    text_anchor: "middle",
                                    class: "fill-background font-mono text-[9px] font-semibold",
                                    "{num}"
                                }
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
    use vmux_ecs::event::{FoldGutter, StyledSpan};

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
