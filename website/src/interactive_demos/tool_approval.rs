use bevy_ecs::message::{Message, MessageReader};
use bevy_ecs::prelude::*;
use dioxus::prelude::*;

use super::ecs_bridge::use_ecs_host;
use crate::i18n::t;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ApprovalDecision {
    Pending,
    AllowedOnce,
    AllowedAlways,
    Denied,
}

#[derive(Resource, Clone, PartialEq, Eq)]
struct ApprovalUiState {
    decision: ApprovalDecision,
    show_diff: bool,
}

#[derive(Message, Clone, Copy)]
enum ApprovalUiEvent {
    ToggleDiff,
    Decide(ApprovalDecision),
}

fn handle_approval(mut events: MessageReader<ApprovalUiEvent>, mut state: ResMut<ApprovalUiState>) {
    for event in events.read() {
        match *event {
            ApprovalUiEvent::ToggleDiff => state.show_diff = !state.show_diff,
            ApprovalUiEvent::Decide(next) => state.decision = next,
        }
    }
}

fn setup_approval(world: &mut World, schedule: &mut Schedule) {
    world.insert_resource(ApprovalUiState {
        decision: ApprovalDecision::Pending,
        show_diff: true,
    });
    schedule.add_systems(handle_approval);
}

fn project_approval(world: &mut World) -> ApprovalUiState {
    world.resource::<ApprovalUiState>().clone()
}

#[component]
pub fn ToolApprovalDemo() -> Element {
    let host = use_ecs_host::<ApprovalUiState, ApprovalUiEvent>(setup_approval, project_approval);
    let state = host.state();

    rsx! {
        div { class: "flex flex-1 flex-col justify-between gap-3",
            div { class: "flex items-center justify-between gap-2 rounded-lg border border-border bg-surface/60 px-3 py-2 text-xs",
                div { class: "flex items-center gap-2",
                    span { class: "inline-flex h-5 w-5 items-center justify-center rounded-md bg-text font-mono text-[10px] font-semibold text-bg",
                        "C"
                    }
                    span { class: "font-medium text-text", "Claude Code" }
                    span { class: "rounded-full border border-border bg-bg px-2 py-0.5 font-mono text-[10px] text-text-muted",
                        "worktree: vmx-724"
                    }
                }
                span {
                    class: match state.decision {
                        ApprovalDecision::Pending => "rounded-full bg-amber-500/15 px-2 py-0.5 font-mono text-[10px] font-medium text-amber-600 dark:text-amber-400",
                        ApprovalDecision::AllowedOnce | ApprovalDecision::AllowedAlways => "rounded-full bg-emerald-500/15 px-2 py-0.5 font-mono text-[10px] font-medium text-emerald-600 dark:text-emerald-400",
                        ApprovalDecision::Denied => "rounded-full bg-rose-500/15 px-2 py-0.5 font-mono text-[10px] font-medium text-rose-600 dark:text-rose-400",
                    },
                    match state.decision {
                        ApprovalDecision::Pending => "Awaiting approval",
                        ApprovalDecision::AllowedOnce => "Allowed once",
                        ApprovalDecision::AllowedAlways => "Allowed always",
                        ApprovalDecision::Denied => "Denied",
                    }
                }
            }

            div { class: "flex flex-1 flex-col gap-3 rounded-xl border border-border-strong bg-surface/40 p-4",
                div { class: "flex items-start justify-between gap-2",
                    div {
                        p { class: "font-mono text-[10px] uppercase tracking-[0.1em] text-text-faint",
                            "shell_exec · mutation gate · ECS tick #{host.ticks()}"
                        }
                        p { class: "mt-1 font-mono text-xs font-medium text-text",
                            "cargo test -p vmux_layout --lib && git status --short"
                        }
                    }
                    button {
                        r#type: "button",
                        class: "shrink-0 cursor-pointer rounded-md border border-border bg-bg px-2 py-1 font-mono text-[10px] text-text-muted hover:text-text",
                        onclick: {
                            let host = host.clone();
                            move |_| host.send(ApprovalUiEvent::ToggleDiff)
                        },
                        if state.show_diff { "Hide diff" } else { "Show diff" }
                    }
                }

                if state.show_diff {
                    div { class: "overflow-x-auto rounded-lg border border-border bg-code-bg p-3 font-mono text-[11px] leading-relaxed",
                        div { class: "text-text-faint", "crates/product/feature/vmux_layout/src/ui/header.rs" }
                        div { class: "text-rose-600 dark:text-rose-400", "- let mask_active = false;" }
                        div { class: "text-emerald-600 dark:text-emerald-400", "+ let mask_active = privacy_masked;" }
                    }
                }

                match state.decision {
                    ApprovalDecision::Pending => rsx! {
                        div { class: "mt-auto flex flex-wrap items-center gap-2 pt-1",
                            button {
                                r#type: "button",
                                class: "cursor-pointer rounded-lg bg-text px-3.5 py-1.5 text-xs font-medium text-bg hover:opacity-90",
                                onclick: {
                                    let host = host.clone();
                                    move |_| host.send(ApprovalUiEvent::Decide(ApprovalDecision::AllowedOnce))
                                },
                                "{t(\"demo-approval-allow\")}"
                            }
                            button {
                                r#type: "button",
                                class: "cursor-pointer rounded-lg border border-border-strong bg-bg px-3.5 py-1.5 text-xs font-medium text-text hover:bg-surface",
                                onclick: {
                                    let host = host.clone();
                                    move |_| host.send(ApprovalUiEvent::Decide(ApprovalDecision::AllowedAlways))
                                },
                                "{t(\"demo-approval-allow-always\")}"
                            }
                            button {
                                r#type: "button",
                                class: "cursor-pointer rounded-lg border border-border bg-bg px-3.5 py-1.5 text-xs font-medium text-rose-600 hover:bg-rose-500/10 dark:text-rose-400",
                                onclick: {
                                    let host = host.clone();
                                    move |_| host.send(ApprovalUiEvent::Decide(ApprovalDecision::Denied))
                                },
                                "{t(\"demo-approval-deny\")}"
                            }
                        }
                    },
                    ApprovalDecision::AllowedOnce | ApprovalDecision::AllowedAlways => rsx! {
                        div { class: "mt-auto flex items-center justify-between gap-2 rounded-lg border border-emerald-500/30 bg-emerald-500/10 px-3 py-2 text-xs text-emerald-700 dark:text-emerald-300",
                            span { class: "font-mono", "✓ {t(\"demo-approval-approved\")} · 18 passed; 0 failed (0.14s)" }
                            button {
                                r#type: "button",
                                class: "shrink-0 cursor-pointer font-medium underline",
                                onclick: {
                                    let host = host.clone();
                                    move |_| host.send(ApprovalUiEvent::Decide(ApprovalDecision::Pending))
                                },
                                "{t(\"demo-interactive-reset\")}"
                            }
                        }
                    },
                    ApprovalDecision::Denied => rsx! {
                        div { class: "mt-auto flex items-center justify-between gap-2 rounded-lg border border-rose-500/30 bg-rose-500/10 px-3 py-2 text-xs text-rose-700 dark:text-rose-300",
                            span { class: "font-mono", "✕ {t(\"demo-approval-denied\")}" }
                            button {
                                r#type: "button",
                                class: "shrink-0 cursor-pointer font-medium underline",
                                onclick: {
                                    let host = host.clone();
                                    move |_| host.send(ApprovalUiEvent::Decide(ApprovalDecision::Pending))
                                },
                                "{t(\"demo-interactive-reset\")}"
                            }
                        }
                    },
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::message::Messages;

    #[test]
    fn approval_ecs_transitions_decision_and_diff_visibility() {
        let mut world = World::new();
        world.insert_resource(Messages::<ApprovalUiEvent>::default());
        let mut schedule = Schedule::default();
        setup_approval(&mut world, &mut schedule);

        world.write_message(ApprovalUiEvent::Decide(ApprovalDecision::AllowedAlways));
        world.write_message(ApprovalUiEvent::ToggleDiff);
        schedule.run(&mut world);

        let snap = project_approval(&mut world);
        assert_eq!(snap.decision, ApprovalDecision::AllowedAlways);
        assert!(!snap.show_diff);
    }
}
