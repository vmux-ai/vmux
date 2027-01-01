use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use bevy_ecs::system::Commands;
use vmux_api::command_bar::CommandBarTab;
use vmux_contract::layout::pane::Pane;
use vmux_contract::layout::stack::{ActiveTabParam, LayoutFocus, Stack};
use vmux_contract::layout::surface::{Browser, StackSurface};
use vmux_ecs::{CommandSet, PageMetadata};
use vmux_manifest::command::{
    CommandBarContextSnapshot, CommandBarWorkspaceSnapshot, ResolvedLocale,
};
use vmux_ui::i18n::{FormattedText, TranslationValue};

pub(crate) struct SnapshotPlugin;

impl Plugin for SnapshotPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<GatheredWorkspaceTabs>()
            .add_systems(Startup, spawn)
            .add_systems(
                Update,
                (gather, publish_workspace_snapshot)
                    .chain()
                    .in_set(CommandSet::WriteBarSnapshots),
            );
    }
}

#[derive(Message)]
struct GatheredWorkspaceTabs {
    active_tab: Option<Entity>,
    pane: Option<Entity>,
    stack: Option<Entity>,
    tabs: Vec<CommandBarTab>,
    stack_count: usize,
}

fn spawn(mut commands: Commands) {
    commands.spawn((
        Name::new("Command bar workspace"),
        CommandBarWorkspaceSnapshot::default(),
    ));
}

fn gather(
    active_tab: ActiveTabParam,
    focus: LayoutFocus,
    surfaces: StackSurface,
    stacks: Query<Option<&ChildOf>, With<Stack>>,
    nodes: Query<(
        Option<&Children>,
        Has<Pane>,
        Option<&PageMetadata>,
        Has<Browser>,
    )>,
    locales: Query<&ResolvedLocale>,
    context: Single<&CommandBarContextSnapshot>,
    mut out: MessageWriter<GatheredWorkspaceTabs>,
) {
    let active_tab_entity = active_tab.get();
    let (_, pane, active_stack) = focus.resolve(active_tab_entity);
    let locale = locales
        .iter()
        .next()
        .map(|resolved| resolved.0.clone())
        .unwrap_or_default();
    let space_name = context.label.as_str();
    let mut tabs = Vec::new();
    if let Some(active_tab_e) = active_tab_entity {
        let active_pane = active_stack.and_then(|stack| {
            stacks
                .get(stack)
                .ok()
                .flatten()
                .map(|child_of| child_of.get())
        });
        let tab_panes = focus.leaves(active_tab_e);
        for (pane_pos, &pane_e) in tab_panes.iter().enumerate() {
            let is_active_pane = active_pane == Some(pane_e);
            let Ok((Some(children), true, _, _)) = nodes.get(pane_e) else {
                continue;
            };
            let mut tab_index = 0usize;
            for child in children.iter() {
                if !stacks.contains(child) {
                    continue;
                }
                let stack_is_active = active_stack == Some(child) && is_active_pane;
                let pane_number = pane_pos as i64 + 1;
                let stack_number = tab_index as i64 + 1;
                let location = if space_name.is_empty() {
                    String::from(FormattedText(
                        &locale,
                        "command-pane-stack-location",
                        &[
                            ("pane", TranslationValue::Number(pane_number)),
                            ("stack", TranslationValue::Number(stack_number)),
                        ],
                    ))
                } else {
                    String::from(FormattedText(
                        &locale,
                        "command-space-pane-stack-location",
                        &[
                            ("space", TranslationValue::String(space_name)),
                            ("pane", TranslationValue::Number(pane_number)),
                            ("stack", TranslationValue::Number(stack_number)),
                        ],
                    ))
                };
                if let Some(browser) = surfaces.current(child)
                    && let Ok((_, _, Some(meta), true)) = nodes.get(browser)
                {
                    tabs.push(CommandBarTab {
                        title: meta.title.clone(),
                        url: meta.url.clone(),
                        pane_id: pane_e.to_bits(),
                        tab_index: tab_index as u32,
                        is_active: stack_is_active,
                        location,
                    });
                }
                tab_index += 1;
            }
        }
    }
    out.write(GatheredWorkspaceTabs {
        active_tab: active_tab_entity,
        pane,
        stack: active_stack,
        tabs,
        stack_count: stacks.iter().count(),
    });
}

fn publish_workspace_snapshot(
    mut gathered: PopulatedMessageReader<GatheredWorkspaceTabs>,
    projects: Query<(&crate::tab::Tab, Option<&crate::tab::TabWorkspace>)>,
    mut state: Single<&mut CommandBarWorkspaceSnapshot>,
) {
    let Some(batch) = gathered.read().last() else {
        return;
    };
    let project_root = 'root: {
        let Some(active_tab) = batch.active_tab else {
            break 'root None;
        };
        let Ok((tab, workspace)) = projects.get(active_tab) else {
            break 'root None;
        };
        if let Some(workspace) = workspace {
            let dir = workspace.project_dir.trim();
            if !dir.is_empty() {
                break 'root Some(dir.to_string());
            }
        }
        let Some(dir) = tab.startup_dir.as_deref() else {
            break 'root None;
        };
        let dir = dir.trim();
        if dir.is_empty() {
            break 'root None;
        }
        Some(dir.to_string())
    };
    let next = CommandBarWorkspaceSnapshot {
        stack: batch.stack,
        pane: batch.pane,
        tabs: batch.tabs.clone(),
        stack_count: batch.stack_count,
        project_root,
    };
    if **state != next {
        **state = next;
    }
}
