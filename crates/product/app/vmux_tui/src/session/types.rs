use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;
use std::time::Instant;

use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_api::protocol::ProcessId;
use vmux_ecs::PageMetadata;
use vmux_setting::state::SettingsUiState;
use vmux_setting::{SettingPlugin, Settings};

use crate::input::DecodedKey;
use crate::navigator::{FileNavigator, NavigatorMode};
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

impl From<(PaneDragTarget, u16, u16)> for PaneWeightResize {
    fn from((target, col, row): (PaneDragTarget, u16, u16)) -> Self {
        let pos = match target.axis {
            SplitAxis::Vertical => col,
            SplitAxis::Horizontal => row,
        };
        let delta = i32::from(pos) - i32::from(target.start_pos);
        let pair_total = (target.previous_grow + target.next_grow).max(0.1);
        let span = f32::from(target.avail_span.max(1));
        let delta_weight = delta as f32 / span * target.total_weight;
        let min_grow = (f32::from(target.min_cells) / span * target.total_weight)
            .min(pair_total * 0.5)
            .max(0.05);
        let max_grow = (pair_total - min_grow).max(min_grow);
        let previous_grow = (target.previous_grow + delta_weight).clamp(min_grow, max_grow);
        let next_grow = (pair_total - previous_grow).max(0.05);
        Self {
            previous: target.previous,
            next: target.next,
            previous_grow,
            next_grow,
        }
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
    pub(crate) active: Option<(Vec<u8>, bool)>,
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

#[derive(Component, Clone, Debug, Default)]
pub(crate) struct CommandPromptHistory {
    pub entries: Vec<String>,
}

#[derive(Component, Clone, Debug, Default)]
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
        Query<'w, 's, (Entity, &'static vmux_ecs::UiState<SettingsUiState>), With<Settings>>,
    pub(crate) space_pickers: Query<'w, 's, (Entity, &'static mut SpacePickerModal)>,
    pub(crate) command_prompts: Query<'w, 's, (Entity, &'static mut CommandPromptModal)>,
    pub(crate) pane_rects: Query<'w, 's, (Entity, &'static PaneRect)>,
    pub(crate) commands: Commands<'w, 's>,
}

impl TuiModals<'_, '_> {
    pub(crate) fn pane_at(&self, col: u16, row: u16) -> Option<(Entity, PaneRect)> {
        self.pane_rects.iter().find_map(|(entity, pane)| {
            let r = pane.rect;
            ((r.x..r.x.saturating_add(r.w)).contains(&col)
                && (r.y..r.y.saturating_add(r.h)).contains(&row))
            .then_some((entity, *pane))
        })
    }

    pub(crate) fn ensure_settings_entity(&mut self) -> Entity {
        if let Some((entity, _)) = self.settings_entities.iter().next() {
            return entity;
        }
        let url = SettingPlugin::url().to_string();
        let page = PageMetadata {
            url,
            ..Default::default()
        };
        self.commands
            .spawn((Name::new("TUI settings"), Settings, page))
            .id()
    }

    pub(crate) fn settings_state(&self) -> SettingsUiState {
        let mut it = self.settings_entities.iter();
        it.find_map(|(_, u)| u.retained.clone()).unwrap_or_default()
    }

    fn close_modals(&mut self, keep_settings: bool) {
        let mut ids: Vec<Entity> = self.space_pickers.iter().map(|(e, _)| e).collect();
        ids.extend(self.navigators.iter().map(|(e, _)| e));
        ids.extend(self.command_prompts.iter().map(|(e, _)| e));
        if !keep_settings {
            ids.extend(self.settings_modals.iter().map(|(e, _)| e));
        }
        for e in ids {
            self.commands.entity(e).try_despawn();
        }
    }

    pub(crate) fn open_settings(&mut self, display: &mut TuiDisplay) {
        self.close_modals(false);
        self.ensure_settings_entity();
        self.commands.spawn(SettingsModal::default());
        display.full_clear = true;
    }

    pub(crate) fn open_navigator(
        &mut self,
        start_dir: PathBuf,
        mode: NavigatorMode,
        display: &mut TuiDisplay,
    ) {
        self.close_modals(matches!(mode, NavigatorMode::PickSettingPath { .. }));
        self.commands.spawn(FileNavigator::from((start_dir, mode)));
        display.full_clear = true;
    }

    pub(crate) fn open_space_picker(&mut self, selected: usize, display: &mut TuiDisplay) {
        self.close_modals(false);
        let mode = SpacePickerMode::Browse;
        self.commands.spawn(SpacePickerModal { selected, mode });
        display.full_clear = true;
    }

    pub(crate) fn open_command_prompt(&mut self, history: &[String], display: &mut TuiDisplay) {
        self.close_modals(false);
        self.commands.spawn(CommandPromptModal {
            history: history.to_vec(),
            ..Default::default()
        });
        display.full_clear = true;
    }
}
