use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use vmux_api::command_bar::{CommandBarPicker, CommandBarResultItem};
use vmux_contract::{CommandBarContribution, CommandBarQueryChanged, ContributionActivated};
#[cfg(test)]
use vmux_ecs::Active;
use vmux_ecs::{ActivateRequest, CommandSet, LastActivatedAt};
use vmux_manifest::command::{CommandBarDismiss, CommandBarOpenRequest, ResolvedLocale};
use vmux_ui::i18n::{Locale, LocalizedText};

use crate::pane::LeafPane;
use crate::space::Space;
#[cfg(test)]
use crate::stack::StackBundle;
use crate::stack::{LayoutFocus, Stack};

#[cfg(test)]
use super::Tab;
#[cfg(test)]
use super::TabBundle;
use super::picker_rows::{PopulatePicker, TabPickerRowsPlugin};
use super::{ChooseTreeRequest, FindWindowRequest, LiveTab, RenameTabRequest, TabHandleSet};

pub(super) struct TabPickerPlugin;

impl Plugin for TabPickerPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(TabPickerRowsPlugin)
            .add_message::<RenameTabPromptRequest>()
            .add_message::<JumpToNodeRequest>()
            .add_message::<CommandBarOpenRequest>()
            .add_systems(Update, jump_to_node.in_set(TabHandleSet::Manage))
            .add_systems(
                Update,
                (open_choose_tree, open_find_window, open_rename)
                    .chain()
                    .in_set(CommandSet::WriteBarRequests),
            )
            .add_observer(contribute)
            .add_observer(contribute_rename)
            .add_observer(activate_contribution);
    }
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct RenameTabPromptRequest {
    pub tab: Entity,
    pub current_name: String,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct JumpToNodeRequest {
    pub space: Option<Entity>,
    pub tab: Option<Entity>,
    pub pane: Option<Entity>,
}

#[derive(Component, Clone, Copy, Debug)]
pub(super) struct TreeJumpContribution {
    pub(super) space: Option<Entity>,
    pub(super) tab: Option<Entity>,
    pub(super) pane: Option<Entity>,
}

#[derive(Component, Clone, Debug)]
struct RenameTabContribution {
    name: String,
}

const CHOOSE_TREE_PICKER: &str = "choose_tree";
const FIND_WINDOW_PICKER: &str = "find_window";
const RENAME_TAB_PICKER: &str = "rename_tab";

fn jump_to_node(
    mut requests: PopulatedMessageReader<JumpToNodeRequest>,
    spaces: Query<(), With<Space>>,
    tabs: Query<&ChildOf, LiveTab>,
    panes: Query<(), LeafPane>,
    focus: LayoutFocus,
    stacks: Query<Entity, With<Stack>>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let resolved_space = request.space.or_else(|| {
            request
                .tab
                .and_then(|tab| tabs.get(tab).ok())
                .map(Relationship::get)
                .filter(|space| spaces.contains(*space))
        });
        if let Some(space) = resolved_space
            && spaces.contains(space)
        {
            commands
                .entity(space)
                .insert(LastActivatedAt(vmux_ecs::UnixMillis::now().0));
        }
        if let Some(tab) = request.tab
            && tabs.contains(tab)
        {
            commands
                .entity(tab)
                .insert(LastActivatedAt(vmux_ecs::UnixMillis::now().0));
        }
        let target_pane = request
            .pane
            .filter(|pane| panes.contains(*pane))
            .or_else(|| {
                request
                    .tab
                    .filter(|tab| tabs.contains(*tab))
                    .and_then(|tab| focus.pane(tab))
            });
        if let Some(pane) = target_pane {
            commands
                .entity(pane)
                .insert(LastActivatedAt(vmux_ecs::UnixMillis::now().0));
            let fallback = focus
                .pane_children
                .get(pane)
                .ok()
                .and_then(|c| c.iter().find(|&e| stacks.contains(e)));
            let target = focus.stack(pane).or(fallback).unwrap_or(pane);
            commands.trigger(ActivateRequest { entity: target });
        }
    }
}

fn open_choose_tree(
    mut requests: PopulatedMessageReader<ChooseTreeRequest>,
    locales: Query<&ResolvedLocale>,
    mut open: MessageWriter<CommandBarOpenRequest>,
) {
    requests.clear();
    let locale = locales
        .iter()
        .next()
        .map_or_else(Locale::default, |l| l.0.clone());
    open.write(CommandBarOpenRequest {
        picker: Some(CommandBarPicker::new(CHOOSE_TREE_PICKER)),
        picker_placeholder: String::from(LocalizedText(&locale, "command-choose-tree")),
        picker_numbered: true,
        keep_open: true,
        ..Default::default()
    });
}

fn open_find_window(
    mut requests: PopulatedMessageReader<FindWindowRequest>,
    locales: Query<&ResolvedLocale>,
    mut open: MessageWriter<CommandBarOpenRequest>,
) {
    requests.clear();
    let locale = locales
        .iter()
        .next()
        .map_or_else(Locale::default, |l| l.0.clone());
    open.write(CommandBarOpenRequest {
        picker: Some(CommandBarPicker::new(FIND_WINDOW_PICKER)),
        picker_placeholder: String::from(LocalizedText(&locale, "command-find-window")),
        picker_typed: true,
        keep_open: true,
        ..Default::default()
    });
}

fn open_rename(
    mut requests: PopulatedMessageReader<RenameTabPromptRequest>,
    locales: Query<&ResolvedLocale>,
    mut open: MessageWriter<CommandBarOpenRequest>,
) {
    requests.clear();
    let locale = locales
        .iter()
        .next()
        .map_or_else(Locale::default, |l| l.0.clone());
    open.write(CommandBarOpenRequest {
        picker: Some(CommandBarPicker::new(RENAME_TAB_PICKER)),
        picker_placeholder: String::from(LocalizedText(&locale, "command-rename-tab-prompt")),
        picker_typed: true,
        keep_open: true,
        ..Default::default()
    });
}

fn contribute_rename(
    trigger: On<CommandBarQueryChanged>,
    existing: Query<(Entity, &ChildOf), With<RenameTabContribution>>,
    mut commands: Commands,
) {
    let request = trigger.event();
    for (entity, parent) in &existing {
        if parent.parent() == request.target {
            commands.entity(entity).despawn();
        }
    }
    let Some(picker) = request.picker.as_ref() else {
        return;
    };
    if picker.as_str() != RENAME_TAB_PICKER {
        return;
    }
    let draft = request.query.trim();
    if draft.is_empty() {
        return;
    }
    commands.spawn((
        Name::new("Rename tab command-bar row"),
        CommandBarContribution {
            row: CommandBarResultItem {
                key: "tab:rename".to_string(),
                title: draft.to_string(),
                subtitle: "Rename active tab".to_string(),
                ..Default::default()
            },
            rank: 0,
            close: false,
            picker: request.picker.clone(),
            preferred: true,
            pre_filtered: true,
            ..Default::default()
        },
        RenameTabContribution {
            name: draft.to_string(),
        },
        ChildOf(request.target),
    ));
}

fn contribute(
    trigger: On<CommandBarQueryChanged>,
    existing: Query<(Entity, &ChildOf), With<TreeJumpContribution>>,
    mut commands: Commands,
) {
    let request = trigger.event();
    for (entity, parent) in &existing {
        if parent.parent() == request.target {
            commands.entity(entity).despawn();
        }
    }
    let Some(picker) = request.picker.as_ref() else {
        return;
    };
    let is_tree = picker.as_str() == CHOOSE_TREE_PICKER;
    if !is_tree && picker.as_str() != FIND_WINDOW_PICKER {
        return;
    }
    commands.trigger(PopulatePicker {
        target: request.target,
        picker: request.picker.clone(),
        is_tree,
        needle: request.query.trim().to_ascii_lowercase(),
    });
}

fn activate_contribution(
    trigger: On<ContributionActivated>,
    jumps: Query<&TreeJumpContribution>,
    renames: Query<&RenameTabContribution>,
    mut jump_requests: MessageWriter<JumpToNodeRequest>,
    mut rename_requests: MessageWriter<RenameTabRequest>,
    mut commands: Commands,
) {
    let event = trigger.event();
    if let Ok(jump) = jumps.get(event.target) {
        jump_requests.write(JumpToNodeRequest {
            space: jump.space,
            tab: jump.tab,
            pane: jump.pane,
        });
        commands.trigger(CommandBarDismiss {
            webview: event.webview,
            restore_keyboard: false,
        });
        return;
    }
    if let Ok(rename) = renames.get(event.target) {
        rename_requests.write(RenameTabRequest {
            tab: None,
            name: Some(rename.name.clone()),
        });
        commands.trigger(CommandBarDismiss {
            webview: event.webview,
            restore_keyboard: false,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pane::PaneBundle;
    use crate::tab::{TabCustomName, TabPlugin};

    #[test]
    fn rename_tab_updates_name_and_marks_custom_name() {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            TabPlugin,
        ))
        .add_message::<crate::TabLayoutSpawnRequest>();
        let space = app.world_mut().spawn((Space, Active)).id();
        let tab = app
            .world_mut()
            .spawn((
                TabBundle::default(),
                Active,
                LastActivatedAt(1),
                ChildOf(space),
            ))
            .id();

        app.world_mut().write_message(RenameTabRequest {
            tab: None,
            name: Some("  Build Logs  ".into()),
        });
        app.update();

        assert_eq!(app.world().get::<Tab>(tab).unwrap().name, "Build Logs");
        assert!(app.world().get::<TabCustomName>(tab).is_some());
    }

    #[test]
    fn rename_tab_without_name_emits_prompt_request() {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            TabPlugin,
        ))
        .add_message::<crate::TabLayoutSpawnRequest>();
        let space = app.world_mut().spawn((Space, Active)).id();
        let tab = app
            .world_mut()
            .spawn((
                TabBundle::default(),
                Active,
                LastActivatedAt(1),
                ChildOf(space),
            ))
            .id();
        app.world_mut().get_mut::<Tab>(tab).unwrap().name = "Alpha".into();

        app.world_mut().write_message(RenameTabRequest {
            tab: None,
            name: None,
        });
        app.update();

        let prompts: Vec<_> = app
            .world_mut()
            .resource_mut::<Messages<RenameTabPromptRequest>>()
            .drain()
            .collect();
        assert_eq!(prompts.len(), 1);
        assert_eq!(prompts[0].tab, tab);
        assert_eq!(prompts[0].current_name, "Alpha");
    }

    #[test]
    fn jump_to_node_activates_target_space_tab_and_pane() {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            TabPlugin,
        ))
        .add_message::<crate::TabLayoutSpawnRequest>();
        let space_a = app
            .world_mut()
            .spawn((Space, Active, LastActivatedAt(1)))
            .id();
        let space_b = app.world_mut().spawn((Space, LastActivatedAt(0))).id();
        let tab_b = app
            .world_mut()
            .spawn((TabBundle::default(), LastActivatedAt(0), ChildOf(space_b)))
            .id();
        let pane_b = app
            .world_mut()
            .spawn((PaneBundle::default(), LastActivatedAt(0), ChildOf(tab_b)))
            .id();
        let stack_b = app
            .world_mut()
            .spawn((StackBundle::default(), LastActivatedAt(0), ChildOf(pane_b)))
            .id();

        app.world_mut().write_message(JumpToNodeRequest {
            space: Some(space_b),
            tab: Some(tab_b),
            pane: Some(pane_b),
        });
        app.update();

        assert!(
            app.world().get::<LastActivatedAt>(space_b).unwrap().0
                > app.world().get::<LastActivatedAt>(space_a).unwrap().0
        );
        assert!(app.world().get::<LastActivatedAt>(tab_b).unwrap().0 > 0);
        assert!(app.world().get::<LastActivatedAt>(pane_b).unwrap().0 > 0);
        assert!(app.world().get::<Stack>(stack_b).is_some());
    }
}
