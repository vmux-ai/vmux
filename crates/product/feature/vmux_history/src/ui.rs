use crate::event::{
    HistoryClearAllRequest, HistoryClearConfirmRequest, HistoryDeleteRequest, HistoryEntry,
    HistoryLoadMoreRequest, HistoryOpenRequest, HistoryQueryRequest, HistorySelectRequest,
};
use crate::state::HistoryUiState;
use dioxus::prelude::*;
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::components::collection_toolbar::CollectionToolbar;
use vmux_ui::components::dialog::ConfirmDialog;
use vmux_ui::components::page::{PageContent, PageShell};
use vmux_ui::components::tooltip::Tooltip;
use vmux_ui::components::virtual_list::{VirtualList, VirtualListRow, VirtualScrollAlign};
use vmux_ui::favicon::Favicon;
use vmux_ui::hooks::{send, use_theme, use_ui_state};
use vmux_ui::i18n::{TranslationValue, translate, translate_with};
use vmux_ui::icon::{LineIcon, LineIconView};
use vmux_ui::platform::Platform;

const SECTION_ROW_HEIGHT: f64 = 34.0;
const ENTRY_ROW_HEIGHT: f64 = 54.0;

#[cfg(feature = "host")]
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
    let query = snapshot.query.clone();
    let entry_count = snapshot.entries.len();
    let total_count = (snapshot.total_count as usize).max(entry_count);
    let clear_confirm_open = snapshot.clear_confirm_open;

    rsx! {
        PageShell {
            HistoryToolbar {
                query,
                visible_count: entry_count,
                total_count,
            }
            PageContent {
                HistoryVirtualList {
                    snapshot,
                    now_ms: Platform::now(),
                    viewport_height: 640.0,
                }
            }
        }
        ConfirmDialog {
            open: clear_confirm_open,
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

#[component]
fn HistoryToolbar(query: String, visible_count: usize, total_count: usize) -> Element {
    let trailing = rsx! {
        Button {
            variant: ButtonVariant::Secondary,
            size: ButtonSize::Xs,
            disabled: visible_count == 0,
            onclick: move |_| {
                let _ = send(&HistoryClearConfirmRequest { open: true });
            },
            LineIconView { icon: LineIcon::Trash, class: "size-3.5".to_string() }
            {translate("history-clear-all")}
        }
    };

    rsx! {
        CollectionToolbar {
            toolbar_label: translate("history-title"),
            search_query: query,
            search_placeholder: translate("history-search"),
            on_search_change: move |query| {
                let _ = send(&HistoryQueryRequest { query });
            },
            visible_count: Some(visible_count),
            total_count: Some(total_count),
            trailing: Some(trailing),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct HistorySectionRowData {
    label: String,
    count: usize,
}

#[derive(Clone, Debug, PartialEq)]
struct HistoryListRow {
    section: Option<HistorySectionRowData>,
    entry: Option<HistoryEntry>,
}

struct HistoryVirtualPlan {
    rows: Vec<HistoryListRow>,
    measured_heights: Vec<Option<f64>>,
    sticky_indices: Vec<usize>,
    pinned_indices: Vec<usize>,
}

#[component]
fn HistoryVirtualList(snapshot: HistoryUiState, now_ms: i64, viewport_height: f64) -> Element {
    let groups = if snapshot.query.trim().is_empty() {
        HistoryTimeline(&snapshot.entries).group_by_day(now_ms)
    } else {
        HistoryTimeline(&snapshot.entries).search_results()
    };
    let plan = HistoryVirtualPlan::from_groups(groups, snapshot.selected_url_bits);
    let rows = plan.rows;
    let row_count = rows.len();
    let selected_bits = snapshot.selected_url_bits;
    let empty = rsx! {
        div { class: "rounded-xl bg-foreground/[0.025] p-6 text-xs text-muted-foreground",
            {translate("common-no-results")}
        }
    };

    rsx! {
        VirtualList {
            item_count: row_count,
            item_height: ENTRY_ROW_HEIGHT,
            viewport_height,
            overscan: 6,
            measured_heights: plan.measured_heights,
            sticky_indices: plan.sticky_indices,
            pinned_indices: plan.pinned_indices,
            scroll_align: VirtualScrollAlign::Auto,
            has_more: snapshot.has_more,
            loading_more: snapshot.loading_more,
            skeleton_tail_count: 3,
            role: "list".to_string(),
            item_role: "listitem".to_string(),
            empty: Some(empty),
            class: "rounded-xl border border-border/60 bg-card/45",
            on_load_more: move |_| {
                let _ = send(&HistoryLoadMoreRequest);
            },
            render_row: move |vrow: VirtualListRow| {
                let Some(row) = rows.get(vrow.index) else {
                    return rsx! {};
                };
                if let Some(section) = &row.section {
                    return rsx! {
                        HistorySectionRow {
                            label: section.label.clone(),
                            count: section.count,
                        }
                    };
                }
                if let Some(entry) = &row.entry {
                    let selected = selected_bits == Some(entry.url_entity_bits);
                    return rsx! {
                        HistoryEntryRow {
                            entry: entry.clone(),
                            selected,
                        }
                    };
                }
                rsx! {}
            },
        }
    }
}

#[component]
fn HistorySectionRow(label: String, count: usize) -> Element {
    rsx! {
        header { class: "flex h-[34px] items-center gap-2 border-b border-border/50 bg-card/95 px-3 backdrop-blur-sm",
            h2 { class: "text-[11px] font-medium uppercase tracking-[0.06em] text-muted-foreground", "{label}" }
            span { class: "text-[10px] tabular-nums text-muted-foreground/55", "{count}" }
        }
    }
}

#[component]
fn HistoryEntryRow(entry: HistoryEntry, selected: bool) -> Element {
    let url = entry.url.clone();
    let url_bits = entry.url_entity_bits;
    let focus_bits = entry.url_entity_bits;
    let delete_bits = entry.url_entity_bits;
    let row_class = if selected {
        "group flex h-[54px] cursor-pointer items-center gap-3 border-b border-border/50 bg-foreground/[0.06] px-3 transition-colors"
    } else {
        "group flex h-[54px] cursor-pointer items-center gap-3 border-b border-border/50 px-3 transition-colors hover:bg-foreground/[0.03]"
    };

    rsx! {
        div {
            tabindex: "0",
            aria_selected: selected,
            class: "{row_class}",
            onfocus: move |_| {
                let _ = send(&HistorySelectRequest {
                    url_entity_bits: Some(focus_bits),
                });
            },
            onclick: move |_| {
                let _ = send(&HistorySelectRequest {
                    url_entity_bits: Some(url_bits),
                });
                let _ = send(&HistoryOpenRequest {
                    url: url.clone(),
                    in_new_stack: true,
                });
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
            span { class: "shrink-0 font-mono text-[10px] tabular-nums text-muted-foreground/70",
                "{HistoryTimeline::format_time(entry.visit_created_at)}"
            }
            Tooltip { label: translate("common-remove"),
                button {
                    r#type: "button",
                    class: "flex size-7 shrink-0 items-center justify-center rounded-md text-muted-foreground opacity-0 transition-opacity group-hover:opacity-100 focus-visible:opacity-100 hover:bg-destructive/10 hover:text-destructive",
                    aria_label: format!(
                        "{}: {}",
                        translate("common-remove"),
                        if entry.title.is_empty() { entry.url.as_str() } else { entry.title.as_str() },
                    ),
                    onclick: move |e: Event<MouseData>| {
                        e.stop_propagation();
                        let _ = send(&HistoryDeleteRequest {
                            url_entity_bits: delete_bits,
                        });
                    },
                    LineIconView { icon: LineIcon::X, class: "size-3.5".to_string() }
                }
            }
        }
    }
}

impl HistoryVirtualPlan {
    fn from_groups(
        groups: Vec<(String, Vec<HistoryEntry>)>,
        selected_url_bits: Option<u64>,
    ) -> Self {
        let capacity = groups.iter().map(|(_, list)| list.len() + 1).sum();
        let mut rows = Vec::with_capacity(capacity);
        let mut measured_heights = Vec::with_capacity(capacity);
        let mut sticky_indices = Vec::with_capacity(groups.len());
        let mut pinned_indices = Vec::new();
        for (label, list) in groups {
            sticky_indices.push(rows.len());
            rows.push(HistoryListRow {
                section: Some(HistorySectionRowData {
                    label,
                    count: list.len(),
                }),
                entry: None,
            });
            measured_heights.push(Some(SECTION_ROW_HEIGHT));
            for entry in list {
                if selected_url_bits == Some(entry.url_entity_bits) {
                    pinned_indices.push(rows.len());
                }
                rows.push(HistoryListRow {
                    section: None,
                    entry: Some(entry),
                });
                measured_heights.push(Some(ENTRY_ROW_HEIGHT));
            }
        }
        Self {
            rows,
            measured_heights,
            sticky_indices,
            pinned_indices,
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
    use dioxus::core::VirtualDom;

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

    #[test]
    fn virtual_history_list_bounds_dom_for_ten_thousand_entries_with_sticky_pinned_and_skeletons() {
        let now = 30 * 86_400_000 + 3_600_000;
        let entries: Vec<HistoryEntry> = (0..10_000_u64)
            .map(|idx| {
                let day_offset = (idx / 500) as i64;
                let ts = now - day_offset * 86_400_000 - (idx % 500) as i64 * 1000;
                HistoryEntry {
                    url_entity_bits: idx + 1,
                    url: format!("https://example.com/page-{idx}"),
                    title: format!("Page #{idx}"),
                    favicon_url: String::new(),
                    visit_created_at: ts,
                    visit_count: 1,
                    last_visited_at: ts,
                }
            })
            .collect();
        let snapshot = HistoryUiState {
            entries,
            total_count: 10_000,
            has_more: true,
            loading_more: true,
            query: String::new(),
            selected_url_bits: Some(5_001),
            clear_confirm_open: false,
        };
        let mut dom = VirtualDom::new_with_props(
            HistoryVirtualList,
            HistoryVirtualListProps {
                snapshot,
                now_ms: now,
                viewport_height: 540.0,
            },
        );
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);

        let mounted_rows = html.matches("data-vmux-virtual-index=").count();
        assert!(html.contains("data-vmux-virtual-list"), "{html}");
        assert!(html.contains("data-vmux-virtual-total=\"10020\""), "{html}");
        assert!(
            mounted_rows > 0 && mounted_rows <= 32,
            "expected O(viewport + overscan) mounted rows for 10k history entries, got {mounted_rows}"
        );
        assert!(html.contains("data-vmux-virtual-sticky=\"true\""), "{html}");
        assert!(html.contains("data-vmux-virtual-pinned=\"true\""), "{html}");
        assert!(html.contains("Page #5000"), "{html}");
        assert!(html.contains("data-vmux-virtual-skeleton"), "{html}");
        assert!(!html.contains("Loading"), "{html}");
    }

    #[test]
    fn history_toolbar_renders_collection_toolbar_counts_and_clear_action() {
        let mut dom = VirtualDom::new_with_props(
            HistoryToolbar,
            HistoryToolbarProps {
                query: "bevy".into(),
                visible_count: 12,
                total_count: 48,
            },
        );
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("data-vmux-collection-toolbar"), "{html}");
        assert!(html.contains("role=\"toolbar\""), "{html}");
        assert!(html.contains("12 / 48"), "{html}");
        assert!(html.contains("data-vmux-collection-search-clear"), "{html}");
    }
}
