#![allow(non_snake_case)]

use crate::event::{
    HistoryClearAllRequest, HistoryClearConfirmRequest, HistoryDeleteRequest, HistoryEntry,
    HistoryLoadMoreRequest, HistoryOpenRequest, HistoryQueryRequest,
};
use crate::state::HistoryUiState;
use dioxus::prelude::*;
use vmux_ui::components::dialog::ConfirmDialog;
use vmux_ui::components::page::{PageContent, PageShell};
use vmux_ui::components::page_address::{PageToolbar, ToolbarControl};
use vmux_ui::components::tooltip::Tooltip;
use vmux_ui::favicon::Favicon;
use vmux_ui::hooks::{send, use_theme, use_ui_state};
use vmux_ui::i18n::{TranslationValue, translate, translate_with};
use vmux_ui::icon::{LineIcon, LineIconView};
use vmux_ui::platform::Platform;

#[cfg(all(feature = "host", not(target_os = "ios")))]
#[vmux_page::page(
    component = Page,
    states = [vmux_api::address::PageAddressUiState, vmux_ui::theme::ThemeUiState, crate::state::HistoryUiState]
)]
pub(crate) struct HistoryPage;

#[component]
pub fn Page() -> Element {
    use_theme();
    let state = use_ui_state::<HistoryUiState>().state;
    let snapshot = state();
    let has_more = snapshot.has_more;
    let query = snapshot.query.clone();

    let load_more = move |e: Event<VisibleData>| {
        if !e.is_intersecting().unwrap_or(false) {
            return;
        }
        if !has_more {
            return;
        }
        let _ = send(&HistoryLoadMoreRequest);
    };

    let groups = if query.trim().is_empty() {
        HistoryTimeline(&snapshot.entries).group_by_day(Platform::now())
    } else {
        HistoryTimeline(&snapshot.entries).search_results()
    };
    let entry_count = snapshot.entries.len();

    rsx! {
        PageShell {
            PageToolbar {
                controls: vec![
                    ToolbarControl::search(query, translate("history-search"), move |query| {
                        let _ = send(&HistoryQueryRequest { query });
                    }),
                    ToolbarControl::button(translate("history-clear-all"), move |_| {
                        let _ = send(&HistoryClearConfirmRequest { open: true });
                    }).icon(LineIcon::Trash).disabled(entry_count == 0),
                ],
            }
            PageContent {
                    for (label, group) in groups {
                        section { class: "mb-6",
                            header { class: "mb-2 flex items-center gap-2 px-1",
                                h2 { class: "text-[11px] font-medium uppercase tracking-[0.06em] text-muted-foreground", "{label}" }
                                span { class: "text-[10px] tabular-nums text-muted-foreground/55", "{group.len()}" }
                            }
                            div { class: "overflow-hidden rounded-lg border border-border/60 bg-card/45",
                                for entry in group {
                                    div {
                                        class: "group flex cursor-pointer items-center gap-3 border-b border-border/50 px-3 py-2.5 transition-colors last:border-b-0 hover:bg-foreground/[0.03]",
                                        onclick: {
                                            let url = entry.url.clone();
                                            move |_| {
                                                let _ = send(&HistoryOpenRequest {
                                                    url: url.clone(),
                                                    in_new_stack: true,
                                                });
                                            }
                                        },
                                        div { class: "flex size-6 shrink-0 items-center justify-center",
                                            Favicon {
                                                favicon_url: entry.favicon_url.clone(),
                                                url: entry.url.clone(),
                                                class: "size-4 shrink-0 rounded-sm object-contain".to_string(),
                                                globe_class: "size-4 shrink-0 text-muted-foreground/75".to_string(),
                                            }
                                        }
                                        div { class: "flex min-w-0 flex-1 flex-col gap-0.5",
                                            span { class: "truncate text-sm font-medium text-foreground",
                                                if entry.title.is_empty() { "{entry.url}" } else { "{entry.title}" }
                                            }
                                            if !entry.title.is_empty() && entry.title != entry.url {
                                                span { class: "truncate text-xs text-muted-foreground", "{entry.url}" }
                                            }
                                        }
                                        span { class: "shrink-0 font-mono text-[10px] tabular-nums text-muted-foreground/70", "{HistoryTimeline::format_time(entry.visit_created_at)}" }
                                        Tooltip { label: translate("common-remove"),
                                            button {
                                                class: "flex size-7 shrink-0 items-center justify-center rounded-md text-muted-foreground opacity-0 transition-opacity group-hover:opacity-100 focus-visible:opacity-100 hover:bg-destructive/10 hover:text-destructive",
                                                aria_label: format!(
                                                    "{}: {}",
                                                    translate("common-remove"),
                                                    if entry.title.is_empty() { entry.url.as_str() } else { entry.title.as_str() },
                                                ),
                                                onclick: {
                                                    let url_bits = entry.url_entity_bits;
                                                    move |e: Event<MouseData>| {
                                                        e.stop_propagation();
                                                        let _ = send(&HistoryDeleteRequest { url_entity_bits: url_bits });
                                                    }
                                                },
                                                LineIconView { icon: LineIcon::X, class: "size-3.5".to_string() }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    div { class: "h-4", onvisible: load_more }
            }
        }
        ConfirmDialog {
            open: state().clear_confirm_open,
            title: translate("history-clear-confirm"),
            description: translate("history-clear-warning"),
            cancel_label: translate("history-cancel"),
            confirm_label: translate("history-clear-all"),
            on_confirm: move |_| {
                let _ = send(&HistoryClearAllRequest);
            },
            on_dismiss: move |_| {
                let _ = send(&HistoryClearConfirmRequest { open: false });
            },
        }
    }
}

struct HistoryTimeline<'a>(&'a [HistoryEntry]);

impl HistoryTimeline<'_> {
    fn search_results(&self) -> Vec<(String, Vec<HistoryEntry>)> {
        let mut list = Vec::new();
        let mut seen_internal: std::collections::BTreeSet<String> =
            std::collections::BTreeSet::new();
        for e in self.0 {
            let trimmed = e.url.trim_end_matches('/');
            if trimmed == "vmux://start" {
                continue;
            }
            if trimmed.starts_with("vmux://") && !seen_internal.insert(trimmed.to_string()) {
                continue;
            }
            list.push(e.clone());
        }
        if list.is_empty() {
            Vec::new()
        } else {
            vec![(translate("history-search"), list)]
        }
    }

    fn group_by_day(&self, now_ms: i64) -> Vec<(String, Vec<HistoryEntry>)> {
        let mut out: Vec<(String, Vec<HistoryEntry>)> = Vec::new();
        let mut current_day: Option<i64> = None;
        let now_day = now_ms / 86_400_000;
        let mut seen_internal: std::collections::BTreeSet<(i64, String)> =
            std::collections::BTreeSet::new();
        for e in self.0 {
            let day = e.visit_created_at / 86_400_000;
            let trimmed = e.url.trim_end_matches('/');
            if trimmed == "vmux://start" {
                continue;
            }
            if trimmed.starts_with("vmux://") && !seen_internal.insert((day, trimmed.to_string())) {
                continue;
            }
            if current_day != Some(day) {
                let delta = (now_day - day).max(0);
                let label = match delta {
                    0 => translate("history-today"),
                    1 => translate("history-yesterday"),
                    d if d < 7 => translate_with(
                        "history-days-ago",
                        &[("count", TranslationValue::Number(d))],
                    ),
                    d => translate_with(
                        "history-day-offset",
                        &[("count", TranslationValue::Number(d))],
                    ),
                };
                out.push((label, Vec::new()));
                current_day = Some(day);
            }
            if let Some((_, list)) = out.last_mut() {
                if list.last().is_some_and(|prev| prev.url == e.url) {
                    continue;
                }
                list.push(e.clone());
            }
        }
        out
    }

    fn format_time(ms: i64) -> String {
        let total_sec = ms / 1000;
        let h = (total_sec % 86400) / 3600;
        let m = (total_sec % 3600) / 60;
        format!("{:02}:{:02}", h, m)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn visit(url: &str, ts: i64) -> HistoryEntry {
        HistoryEntry {
            url: url.into(),
            title: url.into(),
            favicon_url: String::new(),
            visit_created_at: ts,
            last_visited_at: ts,
            visit_count: 1,
            url_entity_bits: 0,
        }
    }

    #[test]
    fn group_by_day_filters_start_noise_and_deduplicates_consecutive_and_internal_routes() {
        let now = 10 * 86_400_000 + 3_600_000;
        let entries = vec![
            visit("vmux://start/", now - 1000),
            visit("vmux://terminal/", now - 2000),
            visit("vmux://terminal/", now - 3000),
            visit("https://docs.rs/bevy_ecs/", now - 4000),
            visit("https://docs.rs/bevy_ecs/", now - 5000),
            visit("vmux://shortcuts/", now - 6000),
            visit("vmux://terminal/", now - 7000),
        ];
        let groups = HistoryTimeline(&entries).group_by_day(now);
        assert_eq!(groups.len(), 1);
        let urls: Vec<&str> = groups[0].1.iter().map(|e| e.url.as_str()).collect();
        assert_eq!(
            urls,
            vec![
                "vmux://terminal/",
                "https://docs.rs/bevy_ecs/",
                "vmux://shortcuts/",
            ]
        );
    }
}
