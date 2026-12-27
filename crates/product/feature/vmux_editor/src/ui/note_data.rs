use dioxus::prelude::*;
use vmux_contract::event::FileLine;
use vmux_ui::i18n::{TranslationValue, translate, translate_with};

use super::note_embeds::{NoteCalendarBlock, NoteMapBlock};
use super::text_style::StyledSpanStyle;

#[component]
pub(super) fn NoteCodeBlock(lang: String, lines: Vec<FileLine>, class: String) -> Element {
    let kind = lang.trim().to_ascii_lowercase();
    if kind == "csv" {
        return rsx! { NoteCsvTable { lines, class } };
    }
    if matches!(kind.as_str(), "chart" | "bar") {
        return rsx! { NoteChartBlock { lines, class } };
    }
    if matches!(kind.as_str(), "map" | "itinerary" | "route") {
        return rsx! { NoteMapBlock { lines, class } };
    }
    if matches!(kind.as_str(), "calendar" | "schedule" | "ical") {
        return rsx! { NoteCalendarBlock { lines, class } };
    }
    rsx! { NotePlainCodeBlock { lines, class } }
}

#[component]
pub(super) fn NotePlainCodeBlock(lines: Vec<FileLine>, class: String) -> Element {
    rsx! {
        pre {
            class: "{class} my-5 overflow-auto rounded-xl border border-border/70 bg-card/80 px-4 py-3.5 font-mono text-[13px] leading-[1.6]",
            for (line_index, line) in lines.iter().enumerate() {
                div { key: "{line_index}",
                    for (span_index, span) in line.spans.iter().enumerate() {
                        span { key: "{span_index}", style: StyledSpanStyle(span).css(), "{span.text}" }
                    }
                }
            }
        }
    }
}

struct CsvRow(Vec<String>);

impl CsvRow {
    fn parse(line: &str) -> Self {
        let mut cells = Vec::new();
        let mut current = String::new();
        let mut quoted = false;
        let mut chars = line.chars().peekable();
        while let Some(ch) = chars.next() {
            if quoted {
                if ch == '"' {
                    if chars.peek() == Some(&'"') {
                        chars.next();
                        current.push('"');
                    } else {
                        quoted = false;
                    }
                } else {
                    current.push(ch);
                }
            } else if ch == '"' {
                quoted = true;
            } else if ch == ',' {
                cells.push(current.trim().to_string());
                current.clear();
            } else {
                current.push(ch);
            }
        }
        cells.push(current.trim().to_string());
        Self(cells)
    }
}

struct ChartPoint {
    label: String,
    value: f64,
    raw: String,
}

impl ChartPoint {
    fn parse_number(raw: &str) -> Option<f64> {
        let trimmed = raw.trim();
        let (negative, rest) = if let Some(rest) = trimmed.strip_prefix('-') {
            (true, rest.trim())
        } else if let Some(rest) = trimmed.strip_prefix('+') {
            (false, rest.trim())
        } else {
            (false, trimmed)
        };
        let rest = rest.trim_start_matches(['$', '€', '£', '¥']).trim();
        let (negative, rest) = if !negative {
            if let Some(rest) = rest.strip_prefix('-') {
                (true, rest.trim())
            } else if let Some(rest) = rest.strip_prefix('+') {
                (false, rest.trim())
            } else {
                (false, rest)
            }
        } else {
            (true, rest)
        };
        let cleaned = rest.replace(',', "").trim_end_matches('%').to_string();
        let parsed = cleaned.parse::<f64>().ok()?;
        if !parsed.is_finite() {
            return None;
        }
        Some(if negative { -parsed } else { parsed })
    }

    fn parse(trimmed: &str) -> Option<Self> {
        if let Some((label, raw_val)) = trimmed.split_once('\t')
            && let Some(value) = Self::parse_number(raw_val)
        {
            return Some(Self {
                label: label.trim().to_string(),
                value,
                raw: raw_val.trim().to_string(),
            });
        }
        if let Some((label, raw_val)) = trimmed.split_once(':')
            && let Some(value) = Self::parse_number(raw_val)
        {
            return Some(Self {
                label: label.trim().to_string(),
                value,
                raw: raw_val.trim().to_string(),
            });
        }
        if trimmed.contains(',') {
            let cells = CsvRow::parse(trimmed).0;
            if cells.len() == 2
                && let Some(value) = Self::parse_number(&cells[1])
            {
                return Some(Self {
                    label: cells[0].clone(),
                    value,
                    raw: cells[1].clone(),
                });
            }
            if let Some((label, raw_val)) = trimmed.rsplit_once(',')
                && let Some(value) = Self::parse_number(raw_val)
            {
                return Some(Self {
                    label: label.trim().to_string(),
                    value,
                    raw: raw_val.trim().to_string(),
                });
            }
        }
        None
    }
}

#[component]
fn NoteCsvTable(lines: Vec<FileLine>, class: String) -> Element {
    let mut rows: Vec<Vec<String>> = Vec::new();
    for line in &lines {
        let text: String = line.spans.iter().map(|span| span.text.as_str()).collect();
        let trimmed = text.trim();
        if trimmed.is_empty() {
            continue;
        }
        rows.push(CsvRow::parse(trimmed).0);
    }
    let Some((header, body)) = rows.split_first() else {
        return rsx! { NotePlainCodeBlock { lines, class } };
    };
    let row_count = body.len();
    rsx! {
        div { class: "{class} my-5 overflow-hidden rounded-xl border border-border/70 bg-card/55",
            div { class: "flex items-center justify-between border-b border-border/50 px-3 py-1.5 text-[10px] font-medium text-muted-foreground",
                span { "CSV" }
                span { class: "tabular-nums",
                    {translate_with("common-items", &[("count", TranslationValue::Number(row_count as i64))])}
                }
            }
            div { class: "overflow-x-auto",
                table { class: "w-full border-collapse text-left text-xs",
                    thead { class: "border-b border-border/50 bg-foreground/[0.025] text-[11px] font-medium text-muted-foreground",
                        tr {
                            for (index, cell) in header.iter().enumerate() {
                                th { key: "h-{index}", class: "px-3 py-2 whitespace-nowrap", "{cell}" }
                            }
                        }
                    }
                    tbody { class: "divide-y divide-border/40",
                        for (r_idx, row) in body.iter().enumerate() {
                            tr { key: "r-{r_idx}", class: "hover:bg-foreground/[0.02]",
                                for (c_idx, cell) in row.iter().enumerate() {
                                    {
                                        let numeric = cell
                                            .trim_start_matches(['$', '€', '£', '¥', '+', '-'])
                                            .replace(',', "")
                                            .trim_end_matches('%')
                                            .parse::<f64>()
                                            .is_ok();
                                        let align = if numeric {
                                            "px-3 py-2 text-right font-mono tabular-nums text-foreground"
                                        } else {
                                            "px-3 py-2 text-foreground/90"
                                        };
                                        rsx! { td { key: "c-{c_idx}", class: "{align}", "{cell}" } }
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
fn NoteChartBlock(lines: Vec<FileLine>, class: String) -> Element {
    let mut series: Vec<ChartPoint> = Vec::new();
    for line in &lines {
        let text: String = line.spans.iter().map(|span| span.text.as_str()).collect();
        let trimmed = text.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(point) = ChartPoint::parse(trimmed) {
            series.push(point);
        }
    }
    if series.is_empty() {
        return rsx! { NotePlainCodeBlock { lines, class } };
    }
    let max_val = series
        .iter()
        .map(|point| point.value.abs())
        .fold(0.0f64, f64::max)
        .max(1.0);
    let total: f64 = series.iter().map(|point| point.value).sum();
    let total_abs: f64 = series.iter().map(|point| point.value.abs()).sum();
    let total_fmt = format!("{total:.2}");
    rsx! {
        div { class: "{class} my-5 overflow-hidden rounded-xl border border-border/70 bg-card/55 p-3.5",
            div { class: "mb-3 flex items-center justify-between text-[11px] font-medium text-muted-foreground",
                span { {translate("knowledge-chart-title")} }
                span { class: "font-mono tabular-nums text-foreground",
                    {format!("{}: {total_fmt}", translate("knowledge-chart-total"))}
                }
            }
            div { class: "flex flex-col gap-2",
                for (index, point) in series.into_iter().enumerate() {
                    {
                        let pct = ((point.value.abs() / max_val) * 100.0).clamp(2.0, 100.0);
                        let share = if total_abs > 0.0 {
                            (point.value.abs() / total_abs) * 100.0
                        } else {
                            0.0
                        };
                        let width_style = format!("width:{pct:.1}%;");
                        rsx! {
                            div { key: "bar-{index}", class: "flex flex-col gap-1",
                                div { class: "flex items-center justify-between gap-2 text-xs",
                                    span { class: "truncate text-foreground/90", "{point.label}" }
                                    span { class: "shrink-0 font-mono text-[11px] tabular-nums text-muted-foreground",
                                        "{point.raw} ({share:.0}%)"
                                    }
                                }
                                div { class: "h-2 w-full overflow-hidden rounded-full bg-foreground/[0.06]",
                                    div { class: "h-full rounded-full bg-foreground/75 transition-all", style: "{width_style}" }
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
    fn chart_point_preserves_thousands_commas_in_colon_and_tab_entries() {
        let colon = ChartPoint::parse("Rent: $1,800").unwrap();
        assert_eq!(colon.label, "Rent");
        assert_eq!(colon.value, 1800.0);
        assert_eq!(colon.raw, "$1,800");

        let tab = ChartPoint::parse("Revenue\t€2,450.50").unwrap();
        assert_eq!(tab.label, "Revenue");
        assert_eq!(tab.value, 2450.5);

        let negative = ChartPoint::parse("Refund: -$200").unwrap();
        assert_eq!(negative.label, "Refund");
        assert_eq!(negative.value, -200.0);

        let quoted = ChartPoint::parse("\"Rent, Utils\", \"$1,800\"").unwrap();
        assert_eq!(quoted.label, "Rent, Utils");
        assert_eq!(quoted.value, 1800.0);
    }
}
