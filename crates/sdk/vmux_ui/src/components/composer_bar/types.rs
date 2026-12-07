use dioxus::prelude::*;
use vmux_api::PageIcon;
use vmux_api::protocol::AcpModeOption;
use vmux_api::session::ModelOptionEntry;
use vmux_api::space::{ProjectBranch, ProjectRow};

use crate::components::project_picker::ProjectPick;

#[derive(Clone, PartialEq)]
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

impl ComposerChip {
    pub fn loading() -> Self {
        Self {
            label: String::new(),
            title: String::new(),
            visual: ComposerChipVisual::Kind,
            loading: true,
            disabled: false,
            on_open: None,
        }
    }

    pub fn ready(label: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            title: title.into(),
            visual: ComposerChipVisual::Kind,
            loading: false,
            disabled: false,
            on_open: None,
        }
    }

    pub fn opens(mut self, on_open: EventHandler<()>) -> Self {
        self.disabled = false;
        self.on_open = Some(on_open);
        self
    }

    pub fn readonly(mut self) -> Self {
        self.disabled = true;
        self.on_open = None;
        self
    }

    pub fn with_agent(mut self, icon: PageIcon, seed: impl Into<String>) -> Self {
        self.visual = ComposerChipVisual::Agent {
            icon,
            seed: seed.into(),
        };
        self
    }

    pub fn with_identity(mut self, seed: impl Into<String>) -> Self {
        let seed = seed.into();
        if !seed.is_empty() {
            self.visual = ComposerChipVisual::Identity { seed };
        }
        self
    }
}

#[derive(Clone, PartialEq)]
pub struct AgentMenuData {
    pub options: Vec<vmux_api::command_bar::CommandPaletteAgent>,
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

impl ComposerMenuKind {
    pub(super) fn skeleton_width(self) -> &'static str {
        match self {
            Self::Agent => "w-12",
            Self::Model => "w-16",
            Self::Effort => "w-12",
            Self::Permission => "w-16",
            Self::Project => "w-16",
            Self::Branch => "w-12",
            Self::LiveView => "w-12",
        }
    }

    pub(super) fn label_class(self) -> &'static str {
        match self {
            Self::Agent => "max-w-28 truncate @max-[28rem]:max-w-20",
            Self::Branch => "max-w-28 truncate font-mono text-ui-xxs @max-[28rem]:max-w-20",
            Self::Project => "max-w-28 truncate @max-[28rem]:max-w-20",
            Self::Effort | Self::Permission => "truncate capitalize",
            _ => "truncate",
        }
    }

    pub(super) fn hides_label_when_tight(self) -> bool {
        matches!(self, Self::LiveView | Self::Permission)
    }
}
