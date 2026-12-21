use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;
use std::time::Instant;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use vmux_api::protocol::ProcessId;
use vmux_ecs::{PageMetadata, UiState};
use vmux_layout::state::LayoutUiState;
use vmux_setting::state::SettingsUiState;
use vmux_setting::{Settings, SettingsPlugin};

use crate::input::DecodedKey;
use crate::navigator::{FileNavigator, NavigatorMode};
use crate::render::FrameRenderer;
use crate::settings::SettingsModal;
use crate::theme::{BarPosition, ThemePreset};
use crate::world::{PaneRect, Rect, SplitAxis};

#[derive(Component)]
pub(crate) struct TuiDisplay {
    pub cols: u16,
    pub rows: u16,
    pub bar_position: BarPosition,
    pub sidebar_width: Option<u16>,
    pub theme: ThemePreset,
    pub explicit_theme: bool,
    pub focus_follows_mouse: bool,
    pub color: bool,
    pub full_clear: bool,
    pub modal_closed: bool,
    pub last_render: Instant,
    pub seen_pane: bool,
    pub exit: Option<Result<(), String>>,
}

pub(crate) struct TuiDisplayLayout<'a>(pub(crate) &'a TuiDisplay);

impl TuiDisplayLayout<'_> {
    pub(crate) fn workspace_rect(self, ui: &LayoutUiState) -> Rect {
        let sidebar_open = ui.layout.map(|l| l.side_sheet_open).unwrap_or(true);
        let header_open = ui.layout.map(|l| l.header_open).unwrap_or(true);
        FrameRenderer::layout_rects(
            self.0.cols,
            self.0.rows,
            sidebar_open,
            header_open,
            self.0.bar_position,
            self.0.sidebar_width,
        )
        .2
    }
}

pub(crate) struct TuiModalCloseFlush<'a>(pub(crate) &'a mut TuiDisplay);

impl TuiModalCloseFlush<'_> {
    pub(crate) fn requeue_tail(
        self,
        queue: &mut TuiInputQueue,
        bytes: &[u8],
        idx: usize,
        flush: bool,
    ) -> bool {
        if !self.0.modal_closed {
            return false;
        }
        self.0.modal_closed = false;
        if idx < bytes.len() {
            queue.chunks.push_front((bytes[idx..].to_vec(), flush));
        }
        true
    }
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct SidebarResizeDrag {
    pub active: Option<u16>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TuiTextSelectAnchor {
    pub terminal: Entity,
    pub process_id: ProcessId,
    pub pane_rect: Rect,
    pub inset: u16,
    pub start_col: u16,
    pub start_row: u16,
    pub dragged: bool,
    pub entered_copy_mode: bool,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct TuiTextSelectDrag {
    pub active: Option<TuiTextSelectAnchor>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PaneDragTarget {
    pub split: Entity,
    pub previous: Entity,
    pub next: Entity,
    pub axis: SplitAxis,
    pub start_pos: u16,
    pub avail_span: u16,
    pub min_cells: u16,
    pub total_weight: f32,
    pub previous_grow: f32,
    pub next_grow: f32,
}

impl PaneDragTarget {
    pub(crate) fn resized_weights(self, col: u16, row: u16) -> (f32, f32) {
        let pos = match self.axis {
            SplitAxis::Vertical => col,
            SplitAxis::Horizontal => row,
        };
        let delta = i32::from(pos) - i32::from(self.start_pos);
        let pair_total = (self.previous_grow + self.next_grow).max(0.1);
        let span = f32::from(self.avail_span.max(1));
        let delta_weight = delta as f32 / span * self.total_weight;
        let min_grow = (f32::from(self.min_cells) / span * self.total_weight)
            .min(pair_total * 0.5)
            .max(0.05);
        let max_grow = (pair_total - min_grow).max(min_grow);
        let previous_grow = (self.previous_grow + delta_weight).clamp(min_grow, max_grow);
        let next_grow = (pair_total - previous_grow).max(0.05);
        (previous_grow, next_grow)
    }
}

#[derive(Component, Clone, Debug, Default)]
pub(crate) struct PaneResizeDrag {
    pub targets: Vec<PaneDragTarget>,
}

#[derive(Message, Clone, Copy, Debug)]
pub(crate) struct PaneWeightResize {
    pub(crate) previous: Entity,
    pub(crate) next: Entity,
    pub(crate) previous_grow: f32,
    pub(crate) next_grow: f32,
}

#[derive(Component, Default)]
pub(crate) struct TuiInputQueue {
    pub(crate) chunks: VecDeque<(Vec<u8>, bool)>,
}

#[derive(Clone)]
pub(super) struct PendingKey {
    pub(super) decoded: DecodedKey,
    pub(super) slice: Vec<u8>,
    pub(super) was_pending: bool,
    pub(super) was_repeating: bool,
    pub(super) released: bool,
}

#[derive(Component, Default)]
pub(super) struct TuiPendingKey(pub(super) Option<PendingKey>);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum SpacePickerMode {
    #[default]
    Browse,
    Create {
        draft: String,
    },
    Rename {
        space_id: String,
        draft: String,
    },
}

#[derive(Component)]
pub(crate) struct SpacePickerModal {
    pub selected: usize,
    pub mode: SpacePickerMode,
}

#[derive(Component, Clone, Debug, Default)]
pub(crate) struct CommandPromptModal {
    pub input: String,
    pub cursor: usize,
    pub history: Vec<String>,
    pub history_index: Option<usize>,
    pub completions: Vec<String>,
    pub draft: String,
    pub error: Option<String>,
    pub notice: Option<String>,
}

#[derive(Resource, Clone, Debug, Default)]
pub(crate) struct CommandPromptHistory {
    pub entries: Vec<String>,
}

#[derive(Resource, Clone, Debug, Default)]
pub(crate) struct TuiPasteBuffers {
    pub entries: Vec<String>,
}

#[derive(Component, Clone, Debug, Default)]
pub(crate) struct TreePickerModal {
    pub selected: usize,
    pub collapsed: HashSet<Entity>,
}

#[derive(Component, Clone, Debug, Default)]
pub(crate) struct FindWindowModal {
    pub query: String,
    pub selected: usize,
}

#[derive(Component, Clone, Debug)]
pub(crate) struct RenameTabModal {
    pub tab: Entity,
    pub draft: String,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct PasteBufferPickerModal {
    pub selected: usize,
}
#[derive(SystemParam)]
pub(crate) struct TuiModals<'w, 's> {
    pub(crate) navigators: Query<'w, 's, (Entity, &'static mut FileNavigator)>,
    pub(crate) settings_modals: Query<'w, 's, (Entity, &'static mut SettingsModal)>,
    pub(crate) settings_entities:
        Query<'w, 's, (Entity, &'static UiState<SettingsUiState>), With<Settings>>,
    pub(crate) space_pickers: Query<'w, 's, (Entity, &'static mut SpacePickerModal)>,
    pub(crate) command_prompts: Query<'w, 's, (Entity, &'static mut CommandPromptModal)>,
    pub(crate) pane_rects: Query<'w, 's, (Entity, &'static PaneRect)>,
    pub(crate) commands: Commands<'w, 's>,
}

impl TuiModals<'_, '_> {
    pub(crate) fn pane_at(&self, col: u16, row: u16) -> Option<(Entity, PaneRect)> {
        self.pane_rects
            .iter()
            .find(|(_, pane)| pane.rect.contains(col, row))
            .map(|(entity, pane)| (entity, *pane))
    }

    pub(crate) fn ensure_settings_entity(&mut self) -> Entity {
        if let Some((entity, _)) = self.settings_entities.iter().next() {
            return entity;
        }
        self.commands
            .spawn((
                Name::new("TUI settings"),
                Settings,
                PageMetadata {
                    url: SettingsPlugin::url().to_string(),
                    ..Default::default()
                },
            ))
            .id()
    }

    pub(crate) fn settings_state(&self) -> SettingsUiState {
        self.settings_entities
            .iter()
            .find_map(|(_, ui)| vmux_ecs::UiStateOps(ui).current().cloned())
            .unwrap_or_default()
    }

    pub(crate) fn open_settings(&mut self, display: &mut TuiDisplay) {
        for (entity, _) in &self.space_pickers {
            self.commands.entity(entity).try_despawn();
        }
        for (entity, _) in &self.navigators {
            self.commands.entity(entity).try_despawn();
        }
        for (entity, _) in &self.settings_modals {
            self.commands.entity(entity).try_despawn();
        }
        self.ensure_settings_entity();
        self.commands.spawn(SettingsModal::open());
        display.full_clear = true;
    }

    pub(crate) fn open_navigator(
        &mut self,
        start_dir: PathBuf,
        mode: NavigatorMode,
        display: &mut TuiDisplay,
    ) {
        for (entity, _) in &self.space_pickers {
            self.commands.entity(entity).try_despawn();
        }
        for (entity, _) in &self.navigators {
            self.commands.entity(entity).try_despawn();
        }
        if !matches!(mode, NavigatorMode::PickSettingPath { .. }) {
            for (entity, _) in &self.settings_modals {
                self.commands.entity(entity).try_despawn();
            }
        }
        self.commands.spawn(FileNavigator::open(start_dir, mode));
        display.full_clear = true;
    }

    pub(crate) fn open_space_picker(&mut self, selected: usize, display: &mut TuiDisplay) {
        for (entity, _) in &self.settings_modals {
            self.commands.entity(entity).try_despawn();
        }
        for (entity, _) in &self.command_prompts {
            self.commands.entity(entity).try_despawn();
        }
        for (entity, _) in &self.space_pickers {
            self.commands.entity(entity).try_despawn();
        }
        self.commands.spawn(SpacePickerModal {
            selected,
            mode: SpacePickerMode::Browse,
        });
        display.full_clear = true;
    }

    pub(crate) fn open_command_prompt(&mut self, history: &[String], display: &mut TuiDisplay) {
        for (entity, _) in &self.space_pickers {
            self.commands.entity(entity).try_despawn();
        }
        for (entity, _) in &self.settings_modals {
            self.commands.entity(entity).try_despawn();
        }
        for (entity, _) in &self.navigators {
            self.commands.entity(entity).try_despawn();
        }
        for (entity, _) in &self.command_prompts {
            self.commands.entity(entity).try_despawn();
        }
        self.commands.spawn(CommandPromptModal {
            history: history.to_vec(),
            ..Default::default()
        });
        display.full_clear = true;
    }
}

type AnyModalFilter = Or<(
    With<SpacePickerModal>,
    With<SettingsModal>,
    With<FileNavigator>,
    With<CommandPromptModal>,
    With<TreePickerModal>,
    With<FindWindowModal>,
    With<RenameTabModal>,
)>;

#[derive(SystemParam)]
pub(crate) struct PowerModalSpawner<'w, 's> {
    modals: Query<'w, 's, Entity, AnyModalFilter>,
    commands: Commands<'w, 's>,
}

impl PowerModalSpawner<'_, '_> {
    pub(crate) fn close_all(&mut self) {
        for entity in &self.modals {
            self.commands.entity(entity).try_despawn();
        }
    }

    pub(crate) fn open_tree_picker(&mut self, display: &mut TuiDisplay) {
        self.close_all();
        self.commands.spawn(TreePickerModal::default());
        display.full_clear = true;
    }

    pub(crate) fn open_find_window(&mut self, query: Option<String>, display: &mut TuiDisplay) {
        self.close_all();
        self.commands.spawn(FindWindowModal {
            query: query.unwrap_or_default(),
            selected: 0,
        });
        display.full_clear = true;
    }

    pub(crate) fn open_rename_tab(
        &mut self,
        tab: Entity,
        current_name: String,
        display: &mut TuiDisplay,
    ) {
        self.close_all();
        self.commands.spawn(RenameTabModal {
            tab,
            draft: current_name,
        });
        display.full_clear = true;
    }
}
