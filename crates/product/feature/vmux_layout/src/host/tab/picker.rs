use bevy::ecs::relationship::Relationship;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use vmux_api::command_bar::{CommandBarPicker, CommandBarResultItem};
use vmux_command::{
    CommandBarDismiss, CommandBarOpenRequest, ResolvedLocale, WriteCommandBarRequests,
};
use vmux_ecs::LastActivatedAt;
use vmux_ecs::{
    Active, CommandBarContribution, CommandBarContributionActivated, CommandBarQueryChanged,
    PageIdentity, PageMetadata,
};
use vmux_ui::i18n::Locale;

use crate::cef::Browser;
use crate::hosted_page::StackSurface;
use crate::pane::{Pane, PaneSplit, PaneStacks};
use crate::presentation::Retiring;
use crate::space::{Space, SpaceId};
use crate::stack::{LayoutFocus, Stack};
use crate::state_source::PagePresentation;

use super::{ChooseTreeRequest, FindWindowRequest, RenameTabRequest, Tab, TabHandleSet};

pub(super) struct TabPickerPlugin;

impl Plugin for TabPickerPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<RenameTabPromptRequest>()
            .add_message::<JumpToNodeRequest>()
            .add_message::<CommandBarOpenRequest>()
            .add_systems(Update, jump_to_node.in_set(TabHandleSet::Manage))
            .add_systems(
                Update,
                (open_choose_tree, open_find_window, open_rename_tab)
                    .chain()
                    .in_set(WriteCommandBarRequests),
            )
            .add_observer(contribute)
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
    mut requests: MessageReader<JumpToNodeRequest>,
    spaces: Query<(), With<Space>>,
    tabs: Query<&ChildOf, (With<Tab>, Without<Retiring>)>,
    panes: Query<(), (With<Pane>, Without<PaneSplit>)>,
    focus: LayoutFocus,
    pane_stacks: PaneStacks,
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
            let target = focus
                .stack(pane)
                .or_else(|| pane_stacks.first(pane))
                .unwrap_or(pane);
            commands.trigger(vmux_ecs::ActivateRequest { entity: target });
        }
    }
}

fn open_choose_tree(
    mut requests: MessageReader<ChooseTreeRequest>,
    locale: Option<Res<ResolvedLocale>>,
    mut open: MessageWriter<CommandBarOpenRequest>,
) {
    if requests.read().count() == 0 {
        return;
    }
    let locale = locale
        .as_deref()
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
    mut requests: MessageReader<FindWindowRequest>,
    locale: Option<Res<ResolvedLocale>>,
    mut open: MessageWriter<CommandBarOpenRequest>,
) {
    if requests.read().count() == 0 {
        return;
    }
    let locale = locale
        .as_deref()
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

fn open_rename_tab(
    mut requests: MessageReader<RenameTabPromptRequest>,
    locale: Option<Res<ResolvedLocale>>,
    mut open: MessageWriter<CommandBarOpenRequest>,
) {
    if requests.read().count() == 0 {
        return;
    }
    let locale = locale
        .as_deref()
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

#[derive(SystemParam)]
struct TreePickerSources<'w, 's> {
    spaces: Query<'w, 's, (Entity, &'static SpaceId, Has<Active>), With<Space>>,
    tabs: Query<'w, 's, (Entity, &'static Tab, &'static ChildOf, Has<Active>), Without<Retiring>>,
    focus: LayoutFocus<'w, 's>,
    pane_stacks: PaneStacks<'w, 's>,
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
    active_panes: Query<'w, 's, Has<Active>, (With<Pane>, Without<PaneSplit>)>,
}

impl TreePickerSources<'_, '_> {
    fn pane_summary(&self, pane: Entity) -> (String, String, String) {
        let Some(stack) = self
            .focus
            .stack(pane)
            .or_else(|| self.pane_stacks.first(pane))
        else {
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
        let Some(metadata) =
            PagePresentation::metadata(pending, presented.map(|(meta, _, _, _)| meta))
        else {
            return ("Pane".to_string(), String::new(), cwd);
        };
        let identity = PagePresentation::identity(
            metadata,
            presented.map(|(meta, _, _, _)| meta),
            presented.and_then(|(_, identity, _, _)| identity),
        );
        let title = PagePresentation::title(metadata, identity);
        (
            if title.is_empty() {
                "Pane".to_string()
            } else {
                title
            },
            metadata.url.clone(),
            cwd,
        )
    }
}

#[derive(SystemParam)]
struct PickerRows<'w, 's> {
    commands: Commands<'w, 's>,
}

impl PickerRows<'_, '_> {
    fn spawn_jump(
        &mut self,
        target: Entity,
        picker: &Option<CommandBarPicker>,
        rank: i32,
        row: CommandBarResultItem,
        preferred: bool,
        jump: TreeJumpContribution,
    ) {
        self.commands.spawn((
            Name::new(format!("Picker row: {}", row.key)),
            CommandBarContribution {
                row,
                rank,
                close: false,
                picker: picker.clone(),
                preferred,
                pre_filtered: true,
                ..Default::default()
            },
            jump,
            ChildOf(target),
        ));
    }

    fn spawn_rename(&mut self, target: Entity, picker: &Option<CommandBarPicker>, query: &str) {
        let draft = query.trim();
        if draft.is_empty() {
            return;
        }
        self.commands.spawn((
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
                picker: picker.clone(),
                preferred: true,
                pre_filtered: true,
                ..Default::default()
            },
            RenameTabContribution {
                name: draft.to_string(),
            },
            ChildOf(target),
        ));
    }
}

#[derive(SystemParam)]
struct TabPaneContributor<'w, 's> {
    sources: TreePickerSources<'w, 's>,
    rows: PickerRows<'w, 's>,
}

impl TabPaneContributor<'_, '_> {
    fn contribute_tab(
        &mut self,
        target: Entity,
        picker: &Option<CommandBarPicker>,
        space_entity: Entity,
        space_name: &str,
        space_active: bool,
        tab_entity: Entity,
        tab_label: &str,
        tab_dir: &str,
        tab_active: bool,
        is_tree: bool,
        needle: &str,
        rank: &mut i32,
    ) {
        let leaves = self.sources.focus.leaves(tab_entity);
        if is_tree
            && (needle.is_empty()
                || tab_label.to_ascii_lowercase().contains(needle)
                || space_name.to_ascii_lowercase().contains(needle))
        {
            let row = CommandBarResultItem {
                key: format!("tree:tab:{}", tab_entity.to_bits()),
                title: format!("  {tab_label}"),
                subtitle: format!("{space_name} · {} panes", leaves.len()),
                active: space_active && tab_active,
                ..Default::default()
            };
            let jump = TreeJumpContribution {
                space: Some(space_entity),
                tab: Some(tab_entity),
                pane: None,
            };
            self.rows
                .spawn_jump(target, picker, *rank, row, false, jump);
            *rank += 1;
        }
        for leaf in leaves {
            let (pane_title, pane_url, pane_cwd) = self.sources.pane_summary(leaf);
            let haystack =
                format!("{space_name} {tab_label} {pane_title} {pane_url} {pane_cwd} {tab_dir}")
                    .to_ascii_lowercase();
            if !needle.is_empty() && !haystack.contains(needle) {
                continue;
            }
            let pane_active =
                space_active && tab_active && self.sources.active_panes.get(leaf).unwrap_or(false);
            let detail = if !pane_cwd.is_empty() {
                pane_cwd
            } else {
                pane_url
            };
            let subtitle = if detail.is_empty() {
                format!("{space_name} › {tab_label}")
            } else {
                format!("{space_name} › {tab_label} · {detail}")
            };
            let title = if is_tree {
                format!("    {pane_title}")
            } else {
                pane_title
            };
            let row = CommandBarResultItem {
                key: format!("tree:pane:{}", leaf.to_bits()),
                title,
                subtitle,
                active: pane_active,
                ..Default::default()
            };
            let jump = TreeJumpContribution {
                space: Some(space_entity),
                tab: Some(tab_entity),
                pane: Some(leaf),
            };
            self.rows
                .spawn_jump(target, picker, *rank, row, !is_tree && *rank == 0, jump);
            *rank += 1;
        }
    }
}

fn contribute(
    trigger: On<CommandBarQueryChanged>,
    existing: Query<
        (Entity, &ChildOf),
        Or<(With<TreeJumpContribution>, With<RenameTabContribution>)>,
    >,
    mut contributor: TabPaneContributor,
) {
    let request = trigger.event();
    for (entity, parent) in &existing {
        if parent.parent() == request.target {
            contributor.rows.commands.entity(entity).despawn();
        }
    }
    let Some(picker) = request.picker.as_ref() else {
        return;
    };
    if picker.is(RENAME_TAB_PICKER) {
        contributor
            .rows
            .spawn_rename(request.target, &request.picker, &request.query);
        return;
    }
    let is_tree = picker.is(CHOOSE_TREE_PICKER);
    if !is_tree && !picker.is(FIND_WINDOW_PICKER) {
        return;
    }
    let needle = request.query.trim().to_ascii_lowercase();
    let mut rank = 0i32;
    let mut spaces: Vec<(Entity, String, bool)> = contributor
        .sources
        .spaces
        .iter()
        .map(|(e, id, active)| (e, id.0.clone(), active))
        .collect();
    spaces.sort_by(|a, b| a.1.cmp(&b.1));
    for (space_entity, space_name, space_active) in spaces {
        let mut space_tabs: Vec<(Entity, String, String, bool)> = contributor
            .sources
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
            let row = CommandBarResultItem {
                key: format!("tree:space:{}", space_entity.to_bits()),
                title: space_name.clone(),
                subtitle: format!("{} tabs", space_tabs.len()),
                active: space_active,
                ..Default::default()
            };
            let jump = TreeJumpContribution {
                space: Some(space_entity),
                tab: None,
                pane: None,
            };
            contributor.rows.spawn_jump(
                request.target,
                &request.picker,
                rank,
                row,
                space_active && needle.is_empty(),
                jump,
            );
            rank += 1;
        }
        for (tab_entity, tab_label, tab_dir, tab_active) in space_tabs {
            contributor.contribute_tab(
                request.target,
                &request.picker,
                space_entity,
                &space_name,
                space_active,
                tab_entity,
                &tab_label,
                &tab_dir,
                tab_active,
                is_tree,
                &needle,
                &mut rank,
            );
        }
    }
}

fn activate_contribution(
    trigger: On<CommandBarContributionActivated>,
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
    use crate::tab::{TabCustomName, TabPlugin};

    #[test]
    fn rename_tab_updates_name_and_marks_custom_name() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, TabPlugin))
            .add_message::<crate::TabLayoutSpawnRequest>();
        let space = app.world_mut().spawn((Space, Active)).id();
        let tab = app
            .world_mut()
            .spawn((Tab::bundle(), Active, LastActivatedAt(1), ChildOf(space)))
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
        app.add_plugins((MinimalPlugins, TabPlugin))
            .add_message::<crate::TabLayoutSpawnRequest>();
        let space = app.world_mut().spawn((Space, Active)).id();
        let tab = app
            .world_mut()
            .spawn((Tab::bundle(), Active, LastActivatedAt(1), ChildOf(space)))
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
        app.add_plugins((MinimalPlugins, TabPlugin))
            .add_message::<crate::TabLayoutSpawnRequest>();
        let space_a = app
            .world_mut()
            .spawn((Space, Active, LastActivatedAt(1)))
            .id();
        let space_b = app.world_mut().spawn((Space, LastActivatedAt(0))).id();
        let tab_b = app
            .world_mut()
            .spawn((Tab::bundle(), LastActivatedAt(0), ChildOf(space_b)))
            .id();
        let pane_b = app
            .world_mut()
            .spawn((Pane::bundle(), LastActivatedAt(0), ChildOf(tab_b)))
            .id();
        let stack_b = app
            .world_mut()
            .spawn((Stack::bundle(), LastActivatedAt(0), ChildOf(pane_b)))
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
