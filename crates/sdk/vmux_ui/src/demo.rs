#[cfg(ui)]
pub use ui_components::{ChapterStepBar, DemoCaptionOverlay};

#[vmux_api::ui_state(Default)]
pub struct DemoCaptionUiState {
    pub active: bool,
    pub index: usize,
    pub total: usize,
    pub title: String,
    pub detail: String,
    pub progress: f32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChapterBarStep {
    pub title: String,
    pub detail: String,
}

#[cfg(ui)]
mod ui_components {
    use super::{ChapterBarStep, DemoCaptionUiState};
    use dioxus::prelude::*;

    #[component]
    pub fn DemoCaptionOverlay(state: DemoCaptionUiState) -> Element {
        if !state.active || state.title.is_empty() {
            return rsx! {};
        }
        let pct = (state.progress * 100.0).clamp(0.0, 100.0);
        let step_num = state.index + 1;
        let total = state.total.max(step_num);
        rsx! {
            div {
                role: "status",
                aria_live: "polite",
                class: "pointer-events-none fixed bottom-6 left-1/2 z-50 w-[min(32rem,calc(100vw-2rem))] -translate-x-1/2 overflow-hidden rounded-xl border border-border bg-card/90 shadow-lg backdrop-blur-md",
                div {
                    aria_hidden: "true",
                    class: "h-[2px] bg-[linear-gradient(90deg,var(--primary-action-start),var(--primary-action-middle),var(--primary-action-end))] transition-[width] duration-150",
                    style: "width: {pct:.1}%",
                }
                div { class: "flex items-baseline gap-3 px-4 py-3",
                    span { class: "shrink-0 font-mono text-[11px] font-medium text-primary",
                        "{step_num:02}/{total:02}"
                    }
                    div { class: "min-w-0",
                        p { class: "truncate text-sm font-medium text-foreground",
                            "{state.title}"
                        }
                        if !state.detail.is_empty() {
                            p { class: "mt-0.5 truncate text-xs text-muted-foreground",
                                "{state.detail}"
                            }
                        }
                    }
                }
            }
        }
    }

    #[component]
    pub fn ChapterStepBar(
        chapters: Vec<ChapterBarStep>,
        active: usize,
        progress_pct: f64,
        on_select: EventHandler<usize>,
    ) -> Element {
        let current = active.min(chapters.len().saturating_sub(1));
        let pct = progress_pct.clamp(0.0, 100.0);
        rsx! {
            div { class: "scrollbar-hidden flex overflow-x-auto divide-x divide-border border-t border-border",
                for (idx, step) in chapters.into_iter().enumerate() {
                    button {
                        r#type: "button",
                        aria_pressed: if idx == current { "true" } else { "false" },
                        class: if idx == current {
                            "relative flex min-w-[12.5rem] flex-1 cursor-pointer flex-col gap-1 bg-accent/50 px-4 py-3 text-left transition-colors duration-150 focus:outline-none focus-visible:ring-1 focus-visible:ring-inset focus-visible:ring-primary/60"
                        } else {
                            "relative flex min-w-[12.5rem] flex-1 cursor-pointer flex-col gap-1 px-4 py-3 text-left transition-colors duration-150 hover:bg-accent/30 focus:outline-none focus-visible:ring-1 focus-visible:ring-inset focus-visible:ring-primary/60"
                        },
                        onclick: move |_| on_select.call(idx),
                        if idx == current {
                            span {
                                aria_hidden: "true",
                                class: "pointer-events-none absolute left-0 top-0 h-[2px] bg-[linear-gradient(90deg,var(--primary-action-start),var(--primary-action-middle),var(--primary-action-end))] transition-[width] duration-150",
                                style: "width: {pct:.1}%",
                            }
                        }
                        span { class: if idx == current { "font-mono text-[11px] text-primary" } else { "font-mono text-[11px] text-muted-foreground" },
                            "{idx + 1:02}"
                        }
                        p { class: if idx == current { "text-sm font-medium text-foreground" } else { "text-sm font-medium text-muted-foreground" },
                            "{step.title}"
                        }
                        if !step.detail.is_empty() {
                            p { class: "text-xs leading-relaxed text-muted-foreground",
                                "{step.detail}"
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
    fn demo_caption_ui_state_rkyv_roundtrip() {
        let original = DemoCaptionUiState {
            active: true,
            index: 1,
            total: 4,
            title: "Save shortlist in Knowledge".to_string(),
            detail: "patch_knowledge updates the comparison table live".to_string(),
            progress: 0.45,
        };
        let bytes = rkyv::to_bytes::<rkyv::rancor::Error>(&original).expect("serialize");
        let recovered = rkyv::from_bytes::<DemoCaptionUiState, rkyv::rancor::Error>(&bytes)
            .expect("deserialize");
        assert_eq!(original, recovered);
    }
}
