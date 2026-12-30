use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use bevy_ecs::system::SystemParam;
use vmux_api::command_bar::{CommandBarPicker, CommandBarResultItem};
use vmux_contract::{CommandBarContribution, CommandBarQueryChanged, ContributionActivated};
use vmux_ecs::{Active, CommandSet, LastActivatedAt, PageIdentity, PageMetadata};
use vmux_feature::command::{CommandBarDismiss, CommandBarOpenRequest, ResolvedLocale};
use vmux_ui::i18n::Locale;

use crate::cef::Browser;
use crate::hosted_page::StackSurface;
use crate::pane::LeafPane;
use crate::presentation::Retiring;
use crate::space::{Space, SpaceId};
#[cfg(test)]
use crate::stack::StackBundle;
use crate::stack::{LayoutFocus, Stack};
use crate::state_source::PagePresentation;

#[cfg(test)]
use super::TabBundle;
use super::{ChooseTreeRequest, FindWindowRequest, LiveTab, RenameTabRequest, Tab, TabHandleSet};

pub(super) struct TabPickerPlugin;

impl Plugin for TabPickerPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<RenameTabPromptRequest>()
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
struct TreeJumpContribution {
    space: Option<Entity>,
    tab: Option<Entity>,
    pane: Option<Entity>,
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
            commands.entity(space).insert(LastActivatedAt::now());
        }
        if let Some(tab) = request.tab
            && tabs.contains(tab)
        {
            commands.entity(tab).insert(LastActivatedAt::now());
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
            commands.entity(pane).insert(LastActivatedAt::now());
            let fallback = focus
                .pane_children
                .get(pane)
                .ok()
                .and_then(|c| c.iter().find(|&e| stacks.contains(e)));
            let target = focus.stack(pane).or(fallback).unwrap_or(pane);
            commands.trigger(vmux_ecs::ActivateRequest { entity: target });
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
        .map_or_else(Locale::preferred, |l| l.0.clone());
    open.write(CommandBarOpenRequest::picker_with(
        CommandBarPicker::new(CHOOSE_TREE_PICKER),
        Vec::new(),
        String::new(),
        locale.translate("command-choose-tree"),
        false,
        true,
    ));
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
        .map_or_else(Locale::preferred, |l| l.0.clone());
    open.write(CommandBarOpenRequest::picker_with(
        CommandBarPicker::new(FIND_WINDOW_PICKER),
        Vec::new(),
        String::new(),
        locale.translate("command-find-window"),
        true,
        false,
    ));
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
        .map_or_else(Locale::preferred, |l| l.0.clone());
    open.write(CommandBarOpenRequest::picker_with(
        CommandBarPicker::new(RENAME_TAB_PICKER),
        Vec::new(),
        String::new(),
        locale.translate("command-rename-tab-prompt"),
        true,
        false,
    ));
}

struct SpawnPickerJump {
    target: Entity,
    picker: Option<CommandBarPicker>,
    rank: i32,
    row: CommandBarResultItem,
    preferred: bool,
    jump: TreeJumpContribution,
}

impl Command for SpawnPickerJump {
    type Out = ();

    fn apply(self, world: &mut World) {
        world.spawn((
            Name::new(format!("Picker row: {}", self.row.key)),
            CommandBarContribution {
                row: self.row,
                rank: self.rank,
                close: false,
                picker: self.picker,
                preferred: self.preferred,
                pre_filtered: true,
                ..Default::default()
            },
            self.jump,
            ChildOf(self.target),
        ));
    }
}

#[derive(SystemParam)]
struct PaneSummaryQuery<'w, 's> {
    focus: LayoutFocus<'w, 's>,
    stacks: Query<'w, 's, Entity, With<Stack>>,
    surfaces: StackSurface<'w, 's>,
    stack_meta: Query<'w, 's, &'static PageMetadata, With<Stack>>,
    browser_meta: Query<
        'w,
        's,
        (
            &'static PageMetadata,
            Option<&'static PageIdentity>,
            Option<&'static vmux_ecs::Cwd>,
            &'static ChildOf,
        ),
        With<Browser>,
    >,
}

impl PaneSummaryQuery<'_, '_> {
    fn pane_summary(&self, pane: Entity) -> (String, String, String) {
        let fallback = self
            .focus
            .pane_children
            .get(pane)
            .ok()
            .and_then(|c| c.iter().find(|&e| self.stacks.contains(e)));
        let Some(stack) = self.focus.stack(pane).or(fallback) else {
            return ("Pane".to_string(), String::new(), String::new());
        };
        let presented = self
            .surfaces
            .current(stack)
            .and_then(|surface| self.browser_meta.get(surface).ok())
            .filter(|(_, _, _, parent)| parent.parent() == stack);
        let pending = self.stack_meta.get(stack).ok();
        let cwd = presented
            .and_then(|(_, _, cwd, _)| cwd)
            .map(|cwd| cwd.0.to_string_lossy().into_owned())
            .unwrap_or_default();
        let Ok(page) = PagePresentation::try_from((
            pending,
            presented.map(|(meta, _, _, _)| meta),
            presented.and_then(|(_, identity, _, _)| identity),
        )) else {
            return ("Pane".to_string(), String::new(), cwd);
        };
        (
            if page.title.is_empty() {
                "Pane".to_string()
            } else {
                page.title
            },
            page.metadata.url.clone(),
            cwd,
        )
    }
}

#[derive(SystemParam)]
struct TreePickerRows<'w, 's> {
    spaces: Query<'w, 's, (Entity, &'static SpaceId, Has<Active>), With<Space>>,
    tabs: Query<'w, 's, (Entity, &'static Tab, &'static ChildOf, Has<Active>), Without<Retiring>>,
    active_panes: Query<'w, 's, Has<Active>, LeafPane>,
}

impl TreePickerRows<'_, '_> {
    fn contribute_tab(
        &self,
        summaries: &PaneSummaryQuery,
        commands: &mut Commands,
        request: &CommandBarQueryChanged,
        space: (Entity, &str, bool),
        tab: (Entity, &str, &str, bool),
        needle: &str,
        rank: &mut i32,
    ) {
        let is_tree = request
            .picker
            .as_ref()
            .is_some_and(|p| p.is(CHOOSE_TREE_PICKER));
        let (space_entity, space_name, space_active) = space;
        let (tab_entity, tab_label, tab_dir, tab_active) = tab;
        let leaves = summaries.focus.leaves(tab_entity);
        if is_tree
            && (needle.is_empty()
                || tab_label.to_ascii_lowercase().contains(needle)
                || space_name.to_ascii_lowercase().contains(needle))
        {
            commands.queue(SpawnPickerJump {
                target: request.target,
                picker: request.picker.clone(),
                rank: *rank,
                row: CommandBarResultItem {
                    key: format!("tree:tab:{}", tab_entity.to_bits()),
                    title: format!("  {tab_label}"),
                    subtitle: format!("{space_name} · {} panes", leaves.len()),
                    active: space_active && tab_active,
                    ..Default::default()
                },
                preferred: false,
                jump: TreeJumpContribution {
                    space: Some(space_entity),
                    tab: Some(tab_entity),
                    pane: None,
                },
            });
            *rank += 1;
        }
        for leaf in leaves {
            let (pane_title, pane_url, pane_cwd) = summaries.pane_summary(leaf);
            let haystack =
                format!("{space_name} {tab_label} {pane_title} {pane_url} {pane_cwd} {tab_dir}")
                    .to_ascii_lowercase();
            if !needle.is_empty() && !haystack.contains(needle) {
                continue;
            }
            let detail = if pane_cwd.is_empty() {
                pane_url
            } else {
                pane_cwd
            };
            commands.queue(SpawnPickerJump {
                target: request.target,
                picker: request.picker.clone(),
                rank: *rank,
                row: CommandBarResultItem {
                    key: format!("tree:pane:{}", leaf.to_bits()),
                    title: if is_tree {
                        format!("    {pane_title}")
                    } else {
                        pane_title
                    },
                    subtitle: if detail.is_empty() {
                        format!("{space_name} › {tab_label}")
                    } else {
                        format!("{space_name} › {tab_label} · {detail}")
                    },
                    active: space_active
                        && tab_active
                        && self.active_panes.get(leaf).unwrap_or(false),
                    ..Default::default()
                },
                preferred: !is_tree && *rank == 0,
                jump: TreeJumpContribution {
                    space: Some(space_entity),
                    tab: Some(tab_entity),
                    pane: Some(leaf),
                },
            });
            *rank += 1;
        }
    }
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
    if !picker.is(RENAME_TAB_PICKER) {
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
    rows: TreePickerRows,
    summaries: PaneSummaryQuery,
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
    let is_tree = picker.is(CHOOSE_TREE_PICKER);
    if !is_tree && !picker.is(FIND_WINDOW_PICKER) {
        return;
    }
    let needle = request.query.trim().to_ascii_lowercase();
    let mut rank = 0i32;
    let mut spaces: Vec<(Entity, String, bool)> = rows
        .spaces
        .iter()
        .map(|(e, id, active)| (e, id.0.clone(), active))
        .collect();
    spaces.sort_by(|a, b| a.1.cmp(&b.1));
    for (space_entity, space_name, space_active) in spaces {
        let mut space_tabs: Vec<(Entity, String, String, bool)> = rows
            .tabs
            .iter()
            .filter(|(_, _, parent, _)| parent.parent() == space_entity)
            .map(|(e, tab, _, active)| {
                let label = if tab.name.is_empty() {
                    "Tab".to_string()
                } else {
                    tab.name.clone()
                };
                (
                    e,
                    label,
                    tab.startup_dir.clone().unwrap_or_default(),
                    active,
                )
            })
            .collect();
        space_tabs.sort_by_key(|(e, _, _, _)| e.to_bits());
        if is_tree && (needle.is_empty() || space_name.to_ascii_lowercase().contains(&needle)) {
            commands.queue(SpawnPickerJump {
                target: request.target,
                picker: request.picker.clone(),
                rank,
                row: CommandBarResultItem {
                    key: format!("tree:space:{}", space_entity.to_bits()),
                    title: space_name.clone(),
                    subtitle: format!("{} tabs", space_tabs.len()),
                    active: space_active,
                    ..Default::default()
                },
                preferred: space_active && needle.is_empty(),
                jump: TreeJumpContribution {
                    space: Some(space_entity),
                    tab: None,
                    pane: None,
                },
            });
            rank += 1;
        }
        for (tab_entity, tab_label, tab_dir, tab_active) in space_tabs {
            rows.contribute_tab(
                &summaries,
                &mut commands,
                request,
                (space_entity, &space_name, space_active),
                (tab_entity, &tab_label, &tab_dir, tab_active),
                &needle,
                &mut rank,
            );
        }
    }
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
        commands.trigger(CommandBarDismiss::new(event.webview, false));
        return;
    }
    if let Ok(rename) = renames.get(event.target) {
        rename_requests.write(RenameTabRequest {
            tab: None,
            name: Some(rename.name.clone()),
        });
        commands.trigger(CommandBarDismiss::new(event.webview, false));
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
