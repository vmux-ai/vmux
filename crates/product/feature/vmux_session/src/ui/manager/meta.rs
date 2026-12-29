use dioxus::prelude::*;
use vmux_api::session::PlanSnapshot;
use vmux_session::{SessionSummary, StageSummary};
use vmux_ui::components::avatar::IdentityOrb;
use vmux_ui::components::dropdown::{Dropdown, DropdownPopup};
use vmux_ui::components::inline_edit::EditableText;
use vmux_ui::components::manager::{ManagerDetailField, ManagerDetailFieldLayout};
use vmux_ui::hooks::send;
use vmux_ui::i18n::{translate, translate_humanized};
use vmux_ui::navigation::PageNavigation;

use super::super::manager_controller::*;
use super::super::manager_model::*;
use super::plan::SessionPlanSection;
use crate::event::{SessionRepository, SessionsDescriptionUpdate, SessionsStageChange};

#[component]
pub(in super::super) fn SessionMetaPanel(
    session: SessionSummary,
    repository: Option<SessionRepository>,
    stages: Vec<StageSummary>,
    #[props(default)] plan: Option<PlanSnapshot>,
) -> Element {
    let presentation = SessionPresentation::new(&session, repository, &stages, &session.stage);
    let plan = plan.filter(|plan| !plan.items.is_empty());
    rsx! {
        aside { class: "flex h-full min-h-0 w-full max-w-[19rem] shrink-0 flex-col border-l border-border/60 bg-background",
            header { class: "flex h-12 shrink-0 items-center pl-5 pr-12",
                h2 { class: "min-w-0 truncate text-xs font-semibold text-foreground/90", {translate("editor-properties")} }
            }
            div { class: "min-h-0 flex-1 overflow-y-auto px-5 pb-5",
                if let Some(plan) = plan {
                    SessionPlanSection { plan }
                }
                SessionDescription { session: session.clone() }
                SessionProperties { session, presentation, stages }
            }
        }
    }
}

#[component]
fn SessionDescription(session: SessionSummary) -> Element {
    rsx! {
        if session.managed {
            EditableDescription {
                session_id: session.id,
                value: session.description,
            }
        } else if !session.description.trim().is_empty() {
            p { class: "mb-4 px-1 text-xs leading-5 text-muted-foreground", "{session.description}" }
        }
    }
}

#[component]
fn SessionProperties(
    session: SessionSummary,
    presentation: SessionPresentation,
    stages: Vec<StageSummary>,
) -> Element {
    let SessionPresentation {
        context,
        stage_target,
        compact_id,
        updated,
        ..
    } = presentation;
    rsx! {
        div { class: "grid gap-3",
            SessionDetailField { label: translate("sessions-stage"),
                if session.managed {
                    StagePicker {
                        target: stage_target,
                        selected: session.stage.clone(),
                        stages,
                    }
                } else {
                    div { class: "flex min-w-0 items-center gap-2 text-[10px] text-foreground/75",
                        span { class: "size-1.5 shrink-0 rounded-full {StageVisual::for_id(&session.stage).dot}" }
                        span { class: "truncate", {translate_humanized(&session.stage)} }
                    }
                }
            }
            if !context.project.is_empty() {
                SessionDetailField { label: translate("resume-column-project"),
                    SessionPropertyLink { url: context.project_url.clone(),
                        IdentityOrb { seed: session.cwd.clone(), alt: context.project.clone(), class: "size-3.5".to_string() }
                        span { class: "truncate", "{context.project}" }
                    }
                }
            }
            if !context.branch.is_empty() {
                SessionDetailField { label: translate("resume-column-branch"),
                    SessionPropertyLink { url: context.git_url.clone(),
                        IdentityOrb { seed: context.branch.clone(), alt: context.branch.clone(), class: "size-3.5".to_string() }
                        code { class: "truncate font-mono", "{context.branch}" }
                    }
                }
            }
            SessionDetailField { label: translate("resume-column-updated"),
                span { class: "truncate text-[10px] text-foreground/75", "{updated}" }
            }
            SessionDetailField { label: translate("schema-id"),
                code { class: "truncate font-mono text-[10px] text-foreground/70", title: "{session.sid}", "{compact_id}" }
            }
            if !session.cwd.is_empty() {
                SessionDetailField { label: translate("sessions-directory"),
                    SessionPropertyLink { url: context.editor_url.clone(),
                        span { class: "break-all font-mono text-[10px]", "{session.cwd}" }
                    }
                }
            }
        }
    }
}

#[component]
fn SessionPropertyLink(url: String, children: Element) -> Element {
    let empty = url.is_empty();
    rsx! {
        a {
            href: (!empty).then_some(url.clone()),
            class: if empty { "flex min-w-0 items-center gap-2 text-[10px] text-foreground/75" } else { "flex min-w-0 cursor-pointer items-center gap-2 text-[10px] text-foreground/75 transition-colors hover:text-primary hover:underline" },
            onclick: move |event: MouseEvent| {
                event.prevent_default();
                event.stop_propagation();
                if !empty { PageNavigation::click(url.clone(), &event); }
            },
            {children}
        }
    }
}

#[component]
fn SessionDetailField(label: String, children: Element) -> Element {
    rsx! {
        ManagerDetailField {
            label,
            layout: ManagerDetailFieldLayout::Inline,
            {children}
        }
    }
}

#[component]
fn EditableDescription(session_id: String, value: String) -> Element {
    let editing = use_signal(|| false);
    let draft = use_signal(|| value.clone());
    let empty = value.is_empty();
    let display_class = if empty {
        "mb-4 block w-full rounded-lg px-3 py-2.5 text-left text-xs leading-5 text-muted-foreground/50 hover:bg-foreground/[0.035]"
    } else {
        "mb-4 block w-full whitespace-pre-wrap rounded-lg px-3 py-2.5 text-left text-xs leading-5 text-foreground/65 hover:bg-foreground/[0.035]"
    };
    rsx! {
        EditableText {
            value,
            editing,
            draft,
            display_class: display_class.to_string(),
            input_class: "mb-4 min-h-20 w-full resize-y rounded-lg bg-foreground/[0.035] px-3 py-2.5 text-xs leading-5 text-foreground outline-none ring-1 ring-inset ring-primary/35".to_string(),
            title: translate("sessions-description"),
            placeholder: translate("sessions-description-placeholder"),
            empty_display: translate("sessions-description-placeholder"),
            multiline: true,
            allow_empty: true,
            trim: false,
            on_commit: move |description| {
                let _ = send(&SessionsDescriptionUpdate {
                    id: session_id.clone(),
                    description,
                });
            },
        }
    }
}

#[component]
pub(super) fn StagePicker(
    target: StageTarget,
    selected: String,
    stages: Vec<StageSummary>,
) -> Element {
    let mut open = use_signal(|| false);
    let stage_dot = StageVisual::for_id(&selected).dot;
    let selected_name = stages
        .iter()
        .find(|stage| stage.id == selected)
        .map(|stage| translate_humanized(&stage.name))
        .unwrap_or_else(|| translate_humanized(&selected));
    rsx! {
        Dropdown {
            open: open(),
            class: "inline-flex w-fit max-w-full min-w-0 justify-self-start".to_string(),
            on_dismiss: move |_| open.set(false),
            button {
                r#type: "button",
                class: "inline-flex h-7 max-w-full min-w-0 cursor-pointer items-center gap-2 rounded-md px-1 text-[10px] text-foreground/75 outline-none hover:bg-foreground/[0.045] focus-visible:bg-foreground/[0.055]",
                title: translate("sessions-stage"),
                aria_expanded: open(),
                onclick: move |_| open.set(!open()),
                span { class: "size-1.5 shrink-0 rounded-full {stage_dot}" }
                span { class: "min-w-0 truncate", "{selected_name}" }
            }
            if open() {
                DropdownPopup { match_width: true, class: "min-w-full p-1",
                    for stage in stages {
                        StagePickerOption {
                            target: target.clone(),
                            selected_id: selected.clone(),
                            stage,
                            open,
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn StagePickerOption(
    target: StageTarget,
    selected_id: String,
    stage: StageSummary,
    mut open: Signal<bool>,
) -> Element {
    let selected = stage.id == selected_id;
    let stage_id = stage.id.clone();
    let dot = StageVisual::for_id(&stage.id).dot;
    let name = translate_humanized(&stage.name);
    let mutations = try_consume_context::<SessionMutations>();
    rsx! {
        button {
            r#type: "button",
            class: if selected {
                "flex h-7 w-full items-center gap-2 rounded-md px-2 text-left text-[10px] text-foreground bg-foreground/[0.07]"
            } else {
                "flex h-7 w-full items-center gap-2 rounded-md px-2 text-left text-[10px] text-muted-foreground hover:bg-foreground/[0.05] hover:text-foreground"
            },
            onclick: move |_| {
                open.set(false);
                if let Some(mutations) = mutations {
                    mutations.change(target.clone(), stage_id.clone());
                } else {
                    let _ = send(&SessionsStageChange {
                        id: target.id.clone(),
                        kind: target.kind.clone(),
                        sid: target.sid.clone(),
                        stage: stage_id.clone(),
                    });
                }
            },
            span { class: "size-1.5 shrink-0 rounded-full {dot}" }
            span { class: "whitespace-nowrap", "{name}" }
        }
    }
}
