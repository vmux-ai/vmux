use dioxus::prelude::*;
use vmux_api::protocol::AcpModeOption;
use vmux_api::session::ModelOptionEntry;

use super::types::{
    AgentMenuData, BranchMenuData, ComposerMenuKind, EffortMenuData, LiveViewMenuData,
    ModelMenuData, PermissionMenuData, ProjectMenuData,
};
use crate::components::agent_menu::AgentMenu;
use crate::components::effort_menu::EffortMenu;
use crate::components::live_view_menu::LiveViewMenu;
use crate::components::model_menu::ModelMenu;
use crate::components::permission_menu::PermissionMenu;
use crate::components::project_picker::{BranchPicker, ProjectPick, ProjectPicker};
use crate::components::prompt_box::PromptPopupPlacement;

#[derive(Clone, PartialEq, Props)]
pub struct ComposerMenusProps {
    pub opened: Option<ComposerMenuKind>,
    pub cursor: usize,
    pub on_hover: EventHandler<usize>,
    pub on_dismiss: EventHandler<()>,
    #[props(default)]
    pub on_selected: Option<EventHandler<()>>,
    #[props(default)]
    pub placement: PromptPopupPlacement,
    #[props(default)]
    pub agent: Option<AgentMenuData>,
    #[props(default)]
    pub model: Option<ModelMenuData>,
    #[props(default)]
    pub effort: Option<EffortMenuData>,
    #[props(default)]
    pub permission: Option<PermissionMenuData>,
    #[props(default)]
    pub project: Option<ProjectMenuData>,
    #[props(default)]
    pub branch: Option<BranchMenuData>,
    #[props(default)]
    pub live_view: Option<LiveViewMenuData>,
}

#[component]
pub fn ComposerMenus(props: ComposerMenusProps) -> Element {
    let ComposerMenusProps {
        opened,
        cursor,
        on_hover,
        on_dismiss,
        on_selected,
        placement,
        agent,
        model,
        effort,
        permission,
        project,
        branch,
        live_view,
    } = props;
    rsx! {
        if opened == Some(ComposerMenuKind::Agent) {
            if let Some(data) = agent {
                AgentMenu {
                    placement,
                    options: data.options,
                    selected_url: data.selected_url,
                    cursor,
                    on_hover,
                    on_select: move |url: String| {
                        if let Some(selected) = on_selected {
                            selected.call(());
                        }
                        data.on_select.call(url);
                    },
                    on_dismiss,
                }
            }
        }
        if opened == Some(ComposerMenuKind::Model) {
            if let Some(data) = model {
                ModelMenu {
                    placement,
                    models: data.models,
                    current_model_id: data.current_model_id,
                    selected: cursor,
                    on_hover,
                    on_select: move |(_index, entry): (usize, ModelOptionEntry)| {
                        if let Some(selected) = on_selected {
                            selected.call(());
                        }
                        data.on_select.call(entry);
                    },
                    on_dismiss,
                }
            }
        }
        if opened == Some(ComposerMenuKind::Effort) {
            if let Some(data) = effort {
                EffortMenu {
                    placement,
                    levels: data.levels,
                    selected: data.selected,
                    cursor,
                    on_hover,
                    on_select: move |level: String| {
                        if let Some(selected) = on_selected {
                            selected.call(());
                        }
                        data.on_select.call(level);
                    },
                    on_dismiss,
                }
            }
        }
        if opened == Some(ComposerMenuKind::Permission) {
            if let Some(data) = permission {
                PermissionMenu {
                    placement,
                    modes: data.modes,
                    current_mode_id: data.current_mode_id,
                    selected: cursor,
                    on_hover,
                    on_select: move |mode: AcpModeOption| {
                        if let Some(selected) = on_selected {
                            selected.call(());
                        }
                        data.on_select.call(mode);
                    },
                    on_dismiss,
                }
            }
        }
        if opened == Some(ComposerMenuKind::Project) {
            if let Some(data) = project {
                ProjectPicker {
                    placement,
                    projects: data.projects,
                    loaded: data.loaded,
                    cursor,
                    on_hover,
                    on_pick: move |pick: ProjectPick| {
                        if let Some(selected) = on_selected {
                            selected.call(());
                        }
                        data.on_pick.call(pick);
                    },
                    on_choose_another: move |()| {
                        if let Some(selected) = on_selected {
                            selected.call(());
                        }
                        data.on_choose_another.call(());
                    },
                    on_dismiss,
                }
            }
        }
        if opened == Some(ComposerMenuKind::Branch) {
            if let Some(data) = branch {
                BranchPicker {
                    placement,
                    project: data.project,
                    branches: data.branches,
                    loaded: data.loaded,
                    cursor,
                    on_hover,
                    on_pick: move |pick: ProjectPick| {
                        if let Some(selected) = on_selected {
                            selected.call(());
                        }
                        data.on_pick.call(pick);
                    },
                    on_dismiss,
                }
            }
        }
        if opened == Some(ComposerMenuKind::LiveView) {
            if let Some(data) = live_view {
                LiveViewMenu {
                    placement,
                    terminal: data.terminal,
                    editor: data.editor,
                    browser: data.browser,
                    cursor,
                    on_hover,
                    on_change: move |next| {
                        if let Some(selected) = on_selected {
                            selected.call(());
                        }
                        data.on_change.call(next);
                    },
                    on_dismiss,
                }
            }
        }
    }
}

#[component]
pub fn ComposerChipIcon(kind: ComposerMenuKind) -> Element {
    let class = "h-3.5 w-3.5 shrink-0";
    match kind {
        ComposerMenuKind::Agent => rsx! {
            svg {
                class,
                view_box: "0 0 24 24",
                fill: "none",
                stroke: "currentColor",
                stroke_width: "1.8",
                stroke_linecap: "round",
                stroke_linejoin: "round",
                rect {
                    x: "4",
                    y: "8",
                    width: "16",
                    height: "11",
                    rx: "3",
                }
                path { d: "M12 4.5v3.5" }
                circle { cx: "12", cy: "3.5", r: "1.2" }
                path { d: "M9 13v1.5" }
                path { d: "M15 13v1.5" }
            }
        },
        ComposerMenuKind::Model => rsx! {
            svg {
                class,
                view_box: "0 0 24 24",
                fill: "none",
                stroke: "currentColor",
                stroke_width: "1.8",
                stroke_linecap: "round",
                stroke_linejoin: "round",
                path { d: "M12 3l1.7 4.6L18 9.3l-4.3 1.7L12 16l-1.7-5L6 9.3l4.3-1.7L12 3Z" }
                path { d: "M19 15l.8 2.2L22 18l-2.2.8L19 21l-.8-2.2L16 18l2.2-.8L19 15Z" }
            }
        },
        ComposerMenuKind::Effort => rsx! {
            svg {
                class,
                view_box: "0 0 24 24",
                fill: "none",
                stroke: "currentColor",
                stroke_width: "1.8",
                stroke_linecap: "round",
                stroke_linejoin: "round",
                path { d: "M12 20a8 8 0 1 1 8-8" }
                path { d: "M12 12l3.5-2" }
            }
        },
        ComposerMenuKind::Permission => rsx! {
            svg {
                class,
                view_box: "0 0 24 24",
                fill: "none",
                stroke: "currentColor",
                stroke_width: "1.8",
                stroke_linecap: "round",
                stroke_linejoin: "round",
                path { d: "M12 3 5 6v5c0 4.6 2.8 8.2 7 10 4.2-1.8 7-5.4 7-10V6l-7-3Z" }
                path { d: "m9.5 12 1.7 1.7 3.5-3.7" }
            }
        },
        ComposerMenuKind::Project => rsx! {
            svg {
                class,
                view_box: "0 0 24 24",
                fill: "none",
                stroke: "currentColor",
                stroke_width: "1.8",
                stroke_linecap: "round",
                stroke_linejoin: "round",
                path { d: "M3 6.5h6l2 2h10v9.5a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V6.5Z" }
            }
        },
        ComposerMenuKind::Branch => rsx! {
            svg {
                class,
                view_box: "0 0 24 24",
                fill: "none",
                stroke: "currentColor",
                stroke_width: "1.8",
                stroke_linecap: "round",
                stroke_linejoin: "round",
                circle { cx: "6", cy: "5", r: "2" }
                circle { cx: "6", cy: "19", r: "2" }
                circle { cx: "18", cy: "12", r: "2" }
                path { d: "M8 5h3a3 3 0 0 1 3 3v1a3 3 0 0 0 3 3" }
                path { d: "M6 7v10" }
            }
        },
        ComposerMenuKind::LiveView => rsx! {
            svg {
                class,
                view_box: "0 0 24 24",
                fill: "none",
                stroke: "currentColor",
                stroke_width: "1.8",
                stroke_linecap: "round",
                stroke_linejoin: "round",
                path { d: "M2.5 12s3.5-6 9.5-6 9.5 6 9.5 6-3.5 6-9.5 6-9.5-6-9.5-6Z" }
                circle { cx: "12", cy: "12", r: "2.8" }
            }
        },
    }
}
