use dioxus::prelude::*;
use vmux_api::PageIcon;
use vmux_api::composer::{AcpModeOption, CommandPaletteAgent, ModelOptionEntry};
use vmux_api::project::{ProjectBranch, ProjectRow};

use crate::components::project_picker::ProjectPick;

#[derive(Clone, Default, PartialEq)]
pub struct ComposerChip {
    pub label: String,
    pub title: String,
    pub visual: ComposerChipVisual,
    pub loading: bool,
    pub disabled: bool,
    pub on_open: Option<EventHandler<()>>,
}

#[derive(Clone, Default, PartialEq)]
pub enum ComposerChipVisual {
    #[default]
    Kind,
    Agent {
        icon: PageIcon,
        seed: String,
    },
    Identity {
        seed: String,
    },
}

#[derive(Clone, PartialEq)]
pub struct AgentMenuData {
    pub options: Vec<CommandPaletteAgent>,
    pub selected_url: String,
    pub on_select: EventHandler<String>,
}

#[derive(Clone, PartialEq)]
pub struct ModelMenuData {
    pub models: Vec<ModelOptionEntry>,
    pub current_model_id: String,
    pub on_select: EventHandler<ModelOptionEntry>,
}

#[derive(Clone, PartialEq)]
pub struct EffortMenuData {
    pub levels: Vec<String>,
    pub selected: String,
    pub on_select: EventHandler<String>,
}

#[derive(Clone, PartialEq)]
pub struct PermissionMenuData {
    pub modes: Vec<AcpModeOption>,
    pub current_mode_id: String,
    pub on_select: EventHandler<AcpModeOption>,
}

#[derive(Clone, PartialEq)]
pub struct ProjectMenuData {
    pub projects: Vec<ProjectRow>,
    pub loaded: bool,
    pub on_pick: EventHandler<ProjectPick>,
    pub on_choose_another: EventHandler<()>,
}

#[derive(Clone, PartialEq)]
pub struct BranchMenuData {
    pub project: String,
    pub branches: Vec<ProjectBranch>,
    pub loaded: bool,
    pub on_pick: EventHandler<ProjectPick>,
}

#[derive(Clone, PartialEq)]
pub struct LiveViewMenuData {
    pub terminal: bool,
    pub editor: bool,
    pub browser: bool,
    pub on_change: EventHandler<(bool, bool, bool)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ComposerMenuKind {
    Agent,
    Model,
    Effort,
    Permission,
    Project,
    Branch,
    LiveView,
}
