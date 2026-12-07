use dioxus::prelude::*;
use vmux_ecs::event::FileLine;
use vmux_ui::i18n::{TranslationValue, translate, translate_with};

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
    rsx! {
        pre {
            class: "{class} my-5 overflow-auto rounded-xl border border-border/70 bg-card/80 px-4 py-3.5 font-mono text-[13px] leading-[1.6]",
            for (line_index, line) in lines.iter().enumerate() {
                div { key: "{line_index}",
                    for (span_index, span) in line.spans.iter().enumerate() {
                        span { key: "{span_index}", style: StyledSpanStyle::of(span), "{span.text}" }
                    }
                }
            }
        }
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
        let mut cells = Vec::new();
        let mut current = String::new();
        let mut quoted = false;
        let mut chars = trimmed.chars().peekable();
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
        rows.push(cells);
    }
    let Some((header, body)) = rows.split_first() else {
        return rsx! {};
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
    let mut series: Vec<(String, f64, String)> = Vec::new();
    for line in &lines {
        let text: String = line.spans.iter().map(|span| span.text.as_str()).collect();
        let trimmed = text.trim();
        if trimmed.is_empty() {
            continue;
        }
        let split = trimmed
            .split_once(',')
            .or_else(|| trimmed.split_once(':'))
            .or_else(|| trimmed.split_once('\t'));
        let Some((label, raw_val)) = split else {
            continue;
        };
        let cleaned = raw_val
            .trim()
            .trim_start_matches(['$', '€', '£', '¥'])
            .replace(',', "");
        if let Ok(value) = cleaned.parse::<f64>()
            && value.is_finite()
        {
            series.push((
                label.trim().to_string(),
                value.max(0.0),
                raw_val.trim().to_string(),
            ));
        }
    }
    if series.is_empty() {
        return rsx! {};
    }
    let max_val = series
        .iter()
        .map(|(_, value, _)| *value)
        .fold(0.0f64, f64::max)
        .max(1.0);
    let total: f64 = series.iter().map(|(_, value, _)| *value).sum();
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
                for (index, (label, value, raw)) in series.into_iter().enumerate() {
                    {
                        let pct = ((value / max_val) * 100.0).clamp(2.0, 100.0);
                        let share = if total > 0.0 { (value / total) * 100.0 } else { 0.0 };
                        let width_style = format!("width:{pct:.1}%;");
                        rsx! {
                            div { key: "bar-{index}", class: "flex flex-col gap-1",
                                div { class: "flex items-center justify-between gap-2 text-xs",
                                    span { class: "truncate text-foreground/90", "{label}" }
                                    span { class: "shrink-0 font-mono text-[11px] tabular-nums text-muted-foreground",
                                        "{raw} ({share:.0}%)"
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
