use dioxus::prelude::*;
use vmux_ui::components::virtual_list::{VirtualList, VirtualListRow, VirtualScrollAlign};
use vmux_ui::i18n::translate;

pub(super) const MAX_RAIL_TICKS: usize = 48;
const JUMP_ROW_HEIGHT: f64 = 28.0;
const JUMP_VIEWPORT_HEIGHT: f64 = 252.0;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct TurnAnchor {
    pub turn_index: usize,
    pub target: String,
    pub label: String,
}

pub(super) struct JumpRailTicks(pub(super) usize);

impl From<JumpRailTicks> for Vec<usize> {
    fn from(ticks: JumpRailTicks) -> Self {
        let total = ticks.0;
        if total <= MAX_RAIL_TICKS {
            return (0..total).collect();
        }
        let mut indices = Vec::with_capacity(MAX_RAIL_TICKS);
        let last = total - 1;
        for step in 0..MAX_RAIL_TICKS {
            indices.push((step * last) / (MAX_RAIL_TICKS - 1));
        }
        indices
    }
}

#[cfg(test)]
impl JumpRailTicks {
    pub(super) fn sample(self) -> Vec<usize> {
        Vec::from(self)
    }
}

#[component]
pub(super) fn TurnJumpRail(
    anchors: Vec<TurnAnchor>,
    on_jump: EventHandler<(usize, String)>,
) -> Element {
    let title = translate("agent-jump-to-turn");
    let sampled_ticks = Vec::from(JumpRailTicks(anchors.len()));
    let item_count = anchors.len();
    rsx! {
        nav {
            aria_label: "{title}",
            class: "group/rail pointer-events-auto fixed right-1.5 top-1/2 z-20 flex -translate-y-1/2 items-center",
            div { class: "flex flex-col items-end gap-1.5 rounded-full py-2 pl-3 pr-1",
                for index in sampled_ticks {
                    if let Some(anchor) = anchors.get(index) {
                        span {
                            key: "rail-tick-{index}-{anchor.target}",
                            title: "{anchor.label}",
                            class: "block h-0.5 w-2 rounded-full bg-foreground/20 transition-all group-hover/rail:w-3 group-hover/rail:bg-foreground/45",
                        }
                    }
                }
            }
            div { class: "pointer-events-none absolute right-4 top-1/2 flex max-h-72 w-56 -translate-y-1/2 flex-col overflow-hidden rounded-xl border border-border bg-popover/95 p-1.5 opacity-0 shadow-lg backdrop-blur-md transition-opacity duration-150 group-hover/rail:pointer-events-auto group-hover/rail:opacity-100 group-focus-within/rail:pointer-events-auto group-focus-within/rail:opacity-100",
                p { class: "shrink-0 px-2 py-1 text-[10px] font-medium uppercase tracking-[0.06em] text-muted-foreground",
                    "{title}"
                }
                VirtualList {
                    id: "chat-turn-jump-list".to_string(),
                    role: "list".to_string(),
                    item_role: "listitem".to_string(),
                    class: "min-h-0 flex-1".to_string(),
                    item_count,
                    item_height: JUMP_ROW_HEIGHT,
                    viewport_height: JUMP_VIEWPORT_HEIGHT,
                    overscan: 4,
                    scroll_align: VirtualScrollAlign::Nearest,
                    render_row: move |vrow: VirtualListRow| {
                        let Some(anchor) = anchors.get(vrow.index) else {
                            return rsx! {};
                        };
                        let turn_index = anchor.turn_index;
                        let target = anchor.target.clone();
                        let label = anchor.label.clone();
                        let display_index = vrow.index + 1;
                        rsx! {
                            button {
                                r#type: "button",
                                class: "flex h-7 w-full cursor-pointer items-center gap-1.5 rounded-lg px-2 text-left text-xs text-muted-foreground transition-colors hover:bg-foreground/[0.06] hover:text-foreground",
                                title: "{label}",
                                onclick: move |_| on_jump.call((turn_index, target.clone())),
                                span { class: "shrink-0 font-mono text-[10px] tabular-nums text-muted-foreground/70", "{display_index}" }
                                span { class: "min-w-0 flex-1 truncate", "{label}" }
                            }
                        }
                    },
                }
            }
        }
    }
}
