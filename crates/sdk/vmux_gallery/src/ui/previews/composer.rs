use dioxus::prelude::component;
use dioxus::prelude::*;
use vmux_ui::components::button::{Button, ButtonVariant};
use vmux_ui::components::composer::{ComposerFrame, PromptComposer, PromptComposerMode};
use vmux_ui::components::composer_bar::{
    AgentMenuData, BranchMenuData, ComposerBar, ComposerChip, ComposerChipVisual, ComposerMenuKind,
    ComposerMenus, EffortMenuData, ModelMenuData, PermissionMenuData, ProjectMenuData,
};
use vmux_ui::components::effort_menu::EffortMenu;
use vmux_ui::components::inline_edit::{EditableText, InlineEdit, InlineTextarea};
use vmux_ui::components::input::Input;
use vmux_ui::components::mcp_menu::McpMenu;
use vmux_ui::components::model_menu::ModelMenu;
use vmux_ui::components::notice::Notice;
use vmux_ui::components::permission_menu::PermissionMenu;
use vmux_ui::components::project_picker::{
    GitRefPicker, ProjectPicker, ProjectSelectPopup, ProjectSelectTrigger,
};
use vmux_ui::components::prompt_box::{PromptBox, PromptPopup, PromptPopupPlacement};
use vmux_ui::components::prompt_media_options::PromptMediaOptions;
use vmux_ui::components::provider_menu::ProviderMenu;
use vmux_ui::i18n::translate;

use crate::ui::Callbacks;
use crate::{Examples, Snapshot, Story, StoryDefinition};

#[component]
pub(crate) fn ComposerPreview(state: Snapshot) -> Element {
    let callbacks = try_use_context::<Callbacks>().unwrap_or_default();
    let revision = state.revision;
    if state.story == Story::PromptBox {
        return rsx! {
            div { class: "mx-auto w-full max-w-xl space-y-6 pb-72",
                for glass in [true, false] {
                    div { class: "relative",
                        p { class: "mb-2 font-mono text-xs text-muted-foreground", "glass: {glass}" }
                        PromptBox { glass,
                            Input { value: state.text.clone(), disabled: state.disabled, class: "min-w-0 flex-1", placeholder: translate("gallery-sample"),
                                oninput: move |event: FormEvent| { callbacks.on_text.call((revision, event.value())); },
                            }
                            Button { disabled: state.disabled, variant: ButtonVariant::Ghost,
                                onclick: move |_| { callbacks.on_menu.call((revision, if glass { "prompt".into() } else { "prompt-flat".into() })); },
                                "+"
                            }
                            if state.menu == if glass { "prompt" } else { "prompt-flat" } {
                                PromptPopup { heading: "PromptPopup", on_dismiss: move |_| { callbacks.on_menu.call((revision, String::new())); },
                                    Button { class: "w-full", onclick: move |_| { callbacks.on_click.call((revision, "PromptPopup".into())); }, {translate("gallery-sample")} }
                                }
                            }
                        }
                    }
                }
            }
        };
    }
    rsx! {
        div { class: "mx-auto w-full max-w-4xl space-y-6 py-16",
            div { class: "flex flex-wrap gap-2",
                Button { variant: ButtonVariant::Secondary,
                    onclick: move |_| { callbacks.on_text.call((revision, translate("gallery-example-review"))); },
                    {translate("gallery-sample")}
                }
                Button { variant: ButtonVariant::Ghost,
                    onclick: move |_| { callbacks.on_checked.call((revision, !state.checked)); },
                    "notice / completion: {state.checked}"
                }
            }
            if state.story == Story::ComposerBar {
                ComposerStrip { state }
            } else {
                ComposerFrame {
                    notice: if state.checked { Some(rsx! { Notice { message: translate("gallery-sample"), attached: true } }) } else { None },
                    PromptComposer {
                        value: state.text.clone(),
                        placeholder: translate("gallery-sample"),
                        accent_color: "var(--primary)",
                        accent_gradient: "from-primary to-primary/70",
                        disabled: state.disabled,
                        attachments: state.examples.attachments.clone(),
                        completion: if state.checked { format!(" {}", translate("gallery-completion")) } else { String::new() },
                        mode: if state.running { PromptComposerMode::Stop } else { PromptComposerMode::Send },
                        action_title: if state.running { translate("common-stop") } else { translate("command-send") },
                        action_enabled: state.running || !state.text.trim().is_empty(),
                        on_input: move |text| { callbacks.on_text.call((revision, text)); },
                        on_keydown: move |event: KeyboardEvent| {
                            if event.key() == Key::Enter && !event.modifiers().shift() {
                                event.prevent_default();
                                callbacks.on_submit.call(revision);
                            }
                        },
                        on_paste: move |_| { callbacks.on_paste.call(revision); },
                        on_attach: move |_| { callbacks.on_attach.call(revision); },
                        on_remove_attachment: move |index| { callbacks.on_remove_attachment.call((revision, index)); },
                        on_action: move |_| {
                            if state.running { callbacks.on_stop.call(revision); }
                            else { callbacks.on_submit.call(revision); }
                        },
                        footer: Some(rsx! { ComposerStrip { state: state.clone() } }),
                    }
                }
            }
        }
    }
}

#[component]
fn ComposerStrip(state: Snapshot) -> Element {
    let callbacks = try_use_context::<Callbacks>().unwrap_or_default();
    let revision = state.revision;
    let examples = Examples::from(&state.examples);
    let opened = match state.menu.as_str() {
        "agent" => Some(ComposerMenuKind::Agent),
        "model" => Some(ComposerMenuKind::Model),
        "effort" => Some(ComposerMenuKind::Effort),
        "permission" => Some(ComposerMenuKind::Permission),
        "project" => Some(ComposerMenuKind::Project),
        "branch" => Some(ComposerMenuKind::Branch),
        _ => None,
    };
    rsx! {
        div { class: "relative @container",
            ComposerBar {
                opened,
                agent: Some(ComposerChip { label: state.agent.clone(), title: "ProviderMenu".into(), visual: ComposerChipVisual::Agent { icon: Default::default(), seed: state.agent.clone() }, loading: false, disabled: state.disabled, on_open: Some(EventHandler::new(move |_| { callbacks.on_menu.call((revision, "agent".into())); })) }),
                model: Some(ComposerChip { label: state.model.clone(), title: "ModelMenu".into(), visual: ComposerChipVisual::Kind, loading: false, disabled: state.disabled, on_open: Some(EventHandler::new(move |_| { callbacks.on_menu.call((revision, "model".into())); })) }),
                effort: Some(ComposerChip { label: state.effort.clone(), title: "EffortMenu".into(), visual: ComposerChipVisual::Kind, loading: false, disabled: state.disabled, on_open: Some(EventHandler::new(move |_| { callbacks.on_menu.call((revision, "effort".into())); })) }),
                permission: Some(ComposerChip { label: state.permission.clone(), title: "PermissionMenu".into(), visual: ComposerChipVisual::Kind, loading: false, disabled: state.disabled, on_open: Some(EventHandler::new(move |_| { callbacks.on_menu.call((revision, "permission".into())); })) }),
                project: Some(ComposerChip { label: state.project.clone(), title: "ProjectPicker".into(), visual: ComposerChipVisual::Identity { seed: state.project.clone() }, loading: false, disabled: state.disabled, on_open: Some(EventHandler::new(move |_| { callbacks.on_menu.call((revision, "project".into())); })) }),
                branch: Some(ComposerChip { label: state.branch.clone(), title: "GitRefPicker".into(), visual: ComposerChipVisual::Kind, loading: false, disabled: state.disabled, on_open: Some(EventHandler::new(move |_| { callbacks.on_menu.call((revision, "branch".into())); })) }),
                is_git_repo: true, workspace_known: true, uncommitted: 3, ahead: 2,
                status: state.status.clone(), active_subagents: 2, active_tasks: 1, queued_count: 3,
            }
            ComposerMenus {
                opened, cursor: state.cursor,
                placement: if state.story == Story::PromptComposer { PromptPopupPlacement::Upward } else { PromptPopupPlacement::Downward },
                on_hover: move |cursor| { callbacks.on_cursor.call((revision, cursor)); },
                on_dismiss: move |_| { callbacks.on_menu.call((revision, String::new())); },
                agent: Some(AgentMenuData { options: state.examples.agents.clone(), selected_url: state.agent.clone(), on_select: EventHandler::new(move |value| { callbacks.on_agent.call((revision, value)); }) }),
                model: Some(ModelMenuData { models: examples.models.clone(), current_model_id: state.model.clone(), on_select: EventHandler::new(move |entry: vmux_api::session::ModelOptionEntry| { callbacks.on_model.call((revision, entry.id)); }) }),
                effort: Some(EffortMenuData { levels: vec!["low".into(), "medium".into(), "high".into()], selected: state.effort.clone(), on_select: EventHandler::new(move |value| { callbacks.on_effort.call((revision, value)); }) }),
                permission: Some(PermissionMenuData { modes: examples.modes.clone(), current_mode_id: state.permission.clone(), on_select: EventHandler::new(move |entry: vmux_api::protocol::AcpModeOption| { callbacks.on_permission.call((revision, entry.id)); }) }),
                project: Some(ProjectMenuData { projects: state.examples.projects.clone(), loaded: true, on_pick: EventHandler::new(move |pick: vmux_ui::components::project_picker::ProjectPick| { callbacks.on_project.call((revision, pick.project)); }), on_choose_another: EventHandler::new(move |_| { callbacks.on_click.call((revision, "ProjectPicker.choose_another".into())); }) }),
                branch: Some(BranchMenuData { project: state.project.clone(), branches: state.examples.branches.clone(), loaded: true, on_pick: EventHandler::new(move |pick: vmux_ui::components::project_picker::ProjectPick| { callbacks.on_branch.call((revision, pick.branch)); }) }),
            }
            div { class: "mt-4 flex flex-wrap gap-1",
                for status in ["idle", "streaming", "awaiting", "installing", "errored", "in_use"] {
                    Button { variant: ButtonVariant::Ghost,
                        onclick: move |_| { callbacks.on_status.call((revision, status.into())); },
                        "{status}"
                    }
                }
            }
        }
    }
}

#[component]
pub(crate) fn EditingPreview(state: Snapshot) -> Element {
    let callbacks = try_use_context::<Callbacks>().unwrap_or_default();
    let revision = state.revision;
    let mut editing = use_signal(|| false);
    let draft = use_signal(|| state.text.clone());
    let mut inline_draft = use_signal(|| state.text.clone());
    let mut multiline_draft = use_signal(|| state.text.clone());
    let active = match state.menu.as_str() {
        "edit-0" => Some(0usize),
        "edit-1" => Some(1usize),
        "edit-2" => Some(2usize),
        _ => None,
    };
    let inline_value = state.text.clone();
    let inline_baseline = state.text.clone();
    let multiline_value = state.text.clone();
    let multiline_baseline = state.text.clone();
    rsx! {
        fieldset { disabled: state.disabled, class: "mx-auto max-w-xl space-y-8",
            div { class: "space-y-3",
                p { class: "font-mono text-xs text-muted-foreground", "EditableText" }
                EditableText {
                    value: state.text.clone(), editing, draft,
                    display_class: "block min-h-8 cursor-text rounded-md bg-foreground/5 p-2",
                    input_class: "w-full rounded-md bg-background p-2 outline-none",
                    title: "EditableText", empty_display: translate("gallery-sample"),
                    allow_empty: true,
                    on_active_change: Some(EventHandler::new(move |started: bool| {
                        if started {
                            callbacks.on_menu.call((revision, "edit-0".into()));
                        } else if active == Some(0) {
                            callbacks.on_menu.call((revision, String::new()));
                        }
                    })),
                    on_commit: move |text| {
                        if active == Some(0) { callbacks.on_text.call((revision, text)); }
                    },
                }
            }
            div { class: "space-y-3",
                p { class: "font-mono text-xs text-muted-foreground", "InlineEdit" }
                if active != Some(1) {
                    Button { variant: ButtonVariant::Secondary, onclick: move |_| {
                        editing.set(false);
                        inline_draft.set(inline_value.clone());
                        callbacks.on_menu.call((revision, "edit-1".into()));
                    }, "editing: false" }
                }
                if active == Some(1) {
                    InlineEdit { draft: inline_draft, class: "w-full rounded-md bg-background p-2", aria_label: "InlineEdit", allow_empty: true,
                        on_commit: move |text| {
                            if active != Some(1) { return; }
                            callbacks.on_menu.call((revision, String::new()));
                            if text != inline_baseline.trim() { callbacks.on_text.call((revision, text)); }
                        },
                        on_cancel: move |_| {
                            if active == Some(1) {
                                callbacks.on_menu.call((revision, String::new()));
                                callbacks.on_click.call((revision, "InlineEdit.cancel".into()));
                            }
                        },
                    }
                }
            }
            div { class: "space-y-3",
                p { class: "font-mono text-xs text-muted-foreground", "InlineTextarea" }
                if active != Some(2) {
                    Button { variant: ButtonVariant::Secondary, onclick: move |_| {
                        editing.set(false);
                        multiline_draft.set(multiline_value.clone());
                        callbacks.on_menu.call((revision, "edit-2".into()));
                    }, "editing: false" }
                }
                if active == Some(2) {
                    InlineTextarea { draft: multiline_draft, class: "w-full rounded-md bg-background p-2", aria_label: "InlineTextarea", allow_empty: true,
                        on_commit: move |text| {
                            if active != Some(2) { return; }
                            callbacks.on_menu.call((revision, String::new()));
                            if text != multiline_baseline.trim() { callbacks.on_text.call((revision, text)); }
                        },
                        on_cancel: move |_| {
                            if active == Some(2) {
                                callbacks.on_menu.call((revision, String::new()));
                                callbacks.on_click.call((revision, "InlineTextarea.cancel".into()));
                            }
                        },
                    }
                }
            }
        }
    }
}

#[component]
pub(crate) fn MenuPreview(state: Snapshot) -> Element {
    let callbacks = try_use_context::<Callbacks>().unwrap_or_default();
    let revision = state.revision;
    if state.story == Story::PromptMediaOptions {
        return rsx! {
            div { class: "mx-auto max-w-md",
                PromptMediaOptions { items: state.examples.media, selected: state.cursor, loading: false,
                    on_hover: move |cursor| { callbacks.on_cursor.call((revision, cursor)); },
                    on_select: move |index| { callbacks.on_click.call((revision, format!("PromptMediaOptions:{index}"))); },
                }
            }
        };
    }
    let menu = match state.story {
        Story::AgentMenu => "agent",
        Story::ModelMenu => "model",
        Story::EffortMenu => "effort",
        Story::PermissionMenu => "permission",
        Story::ProjectPicker => "project",
        Story::McpMenu => "mcp",
        _ => "",
    };
    rsx! {
        fieldset { disabled: state.disabled, class: "mx-auto w-full max-w-lg space-y-6",
            div { class: "relative min-h-80",
                Button { variant: ButtonVariant::Secondary,
                    onclick: move |_| { callbacks.on_menu.call((revision, menu.into())); },
                    "{StoryDefinition::from(state.story).title}"
                }
                if state.menu == menu {
                    MenuPopup { state: state.clone() }
                }
            }
            if state.story == Story::ProjectPicker {
                div { class: "relative min-h-80",
                    ProjectSelectTrigger { label: state.project.clone(), title: "ProjectSelectTrigger", open: state.menu == "project-select",
                        onclick: move |_| { callbacks.on_menu.call((revision, "project-select".into())); },
                    }
                    if state.menu == "project-select" {
                        ProjectSelectPopup {
                            projects: state.examples.projects.clone(), selected_path: state.project.clone(),
                            on_pick: move |row: vmux_api::space::ProjectRow| { callbacks.on_project.call((revision, row.path)); },
                            on_add: move |_| { callbacks.on_click.call((revision, "ProjectSelectPopup.add".into())); },
                        }
                    }
                }
                div { class: "relative min-h-80",
                    Button { onclick: move |_| { callbacks.on_menu.call((revision, "branch".into())); }, "GitRefPicker" }
                    if state.menu == "branch" {
                        GitRefPicker { project: state.project.clone(), branches: state.examples.branches.clone(), loaded: true,
                            on_hover: move |cursor| { callbacks.on_cursor.call((revision, cursor)); },
                            on_pick: move |pick: vmux_ui::components::project_picker::ProjectPick| { callbacks.on_branch.call((revision, pick.branch)); },
                            on_dismiss: move |_| { callbacks.on_menu.call((revision, String::new())); },
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn MenuPopup(state: Snapshot) -> Element {
    let callbacks = try_use_context::<Callbacks>().unwrap_or_default();
    let revision = state.revision;
    let examples = Examples::from(&state.examples);
    let hover = EventHandler::new(move |cursor| {
        callbacks.on_cursor.call((revision, cursor));
    });
    let dismiss = EventHandler::new(move |_| {
        callbacks.on_menu.call((revision, String::new()));
    });
    match state.story {
        Story::AgentMenu => rsx! { ProviderMenu {
            options: state.examples.agents, selected_url: state.agent, cursor: state.cursor,
            on_hover: hover, on_dismiss: dismiss,
            on_select: move |value| { callbacks.on_agent.call((revision, value)); },
        } },
        Story::ModelMenu => rsx! { ModelMenu {
            models: examples.models, current_model_id: state.model, selected: state.cursor, on_hover: hover, on_dismiss: dismiss,
            on_select: move |(_, entry): (usize, vmux_api::session::ModelOptionEntry)| { callbacks.on_model.call((revision, entry.id)); },
        } },
        Story::EffortMenu => rsx! { EffortMenu {
            levels: vec!["low".into(), "medium".into(), "high".into()], selected: state.effort, cursor: state.cursor, on_hover: hover, on_dismiss: dismiss,
            on_select: move |value| { callbacks.on_effort.call((revision, value)); },
        } },
        Story::PermissionMenu => rsx! { PermissionMenu {
            modes: examples.modes, current_mode_id: state.permission, selected: state.cursor, on_hover: hover, on_dismiss: dismiss,
            on_select: move |entry: vmux_api::protocol::AcpModeOption| { callbacks.on_permission.call((revision, entry.id)); },
        } },
        Story::ProjectPicker => rsx! { ProjectPicker {
            projects: state.examples.projects, loaded: true, cursor: state.cursor, on_hover: hover, on_dismiss: dismiss,
            on_pick: move |pick: vmux_ui::components::project_picker::ProjectPick| { callbacks.on_project.call((revision, pick.project)); },
            on_choose_another: move |_| { callbacks.on_click.call((revision, "ProjectPicker.choose_another".into())); },
        } },
        Story::McpMenu => rsx! { McpMenu {
            entries: state.examples.mcp.servers.clone(), state: state.examples.mcp, selected: state.cursor,
            connectors_url: Some("app://tools/connectors".to_string()),
            on_hover: hover, on_dismiss: dismiss,
            on_select: move |index| { callbacks.on_click.call((revision, format!("McpMenu:{index}"))); },
        } },
        _ => rsx! {},
    }
}
