use crate::{
    TabLayoutSpawnRequest,
    event::PANE_GAP_PX,
    host::command::LayoutRequestSet,
    pane::{Pane, PaneBundle, PaneSplit, PaneSplitDirection},
    presentation::Transition,
    settings::LayoutSettings,
    space::Space,
    stack::StackBundle,
    tab::{Tab, TabBundle},
};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::Commands;
use bevy_transform::prelude::*;
use vmux_cef::prelude::HostWindow;
use vmux_contract::{EffectiveStartupUrl, PendingPrompt};
use vmux_ecs::{Active, PageOpenRequest, PageOpenSet, PageOpenTarget};
use vmux_ecs::{CreatedAt, LastActivatedAt};
use vmux_flex::prelude::*;

use super::WindowShellSet;

pub(crate) struct LayoutSpawnPlugin;

impl Plugin for LayoutSpawnPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<crate::LauncherDismissRequest>()
            .add_message::<TabLayoutSpawnRequest>()
            .add_message::<PageOpenRequest>()
            .add_systems(
                Update,
                spawn
                    .in_set(TabLayoutSpawnSet)
                    .after(LayoutRequestSet::Handle)
                    .after(WindowShellSet)
                    .before(crate::stack::OpenStartupPageSet)
                    .before(PageOpenSet::ResolveTarget),
            );
    }
}

#[derive(SystemSet, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct TabLayoutSpawnSet;

fn spawn(
    mut reader: PopulatedMessageReader<TabLayoutSpawnRequest>,
    mut page_open_requests: MessageWriter<PageOpenRequest>,
    spaces: Query<&EffectiveStartupUrl, With<Space>>,
    active_tabs: Query<(Entity, &ChildOf), (With<Tab>, With<Active>)>,
    transitions: Query<&Transition>,
    settings: Query<&LayoutSettings>,
    mut commands: Commands,
) {
    let gap_px = settings.iter().next().map_or(PANE_GAP_PX, |s| s.pane.gap);
    let gap = crate::pane::PaneSplitGaps::from((PaneSplitDirection::Row, gap_px));
    let split_node = Node {
        flex_grow: 1.0,
        flex_basis: Val::Px(0.0),
        min_height: Val::Px(0.0),
        column_gap: gap.column_gap,
        row_gap: gap.row_gap,
        ..Default::default()
    };
    for request in reader.read() {
        let Ok(startup_url) = spaces.get(request.space) else {
            continue;
        };
        let startup_dir = request
            .startup_dir
            .as_deref()
            .and_then(|d| d.canonicalize().ok().filter(|p| p.is_dir()))
            .and_then(|d| d.to_str().map(str::to_string));
        let now = CreatedAt::now();
        let activated = if request.focus {
            LastActivatedAt::now()
        } else {
            LastActivatedAt(0)
        };
        let tab = Tab {
            name: request.name.clone().unwrap_or_default(),
            startup_dir,
        };
        let tab_e = commands
            .spawn((TabBundle::default(), activated, now, ChildOf(request.space)))
            .insert(tab)
            .id();
        let split_root = commands
            .spawn((
                Pane,
                PaneSplit {
                    direction: PaneSplitDirection::Row,
                },
                HostWindow(request.primary_window),
                super::WindowHost(request.primary_window),
                Transform::default(),
                split_node.clone(),
                ChildOf(tab_e),
            ))
            .id();
        let leaf = commands
            .spawn((PaneBundle::default(), activated, ChildOf(split_root)))
            .id();
        let stack = commands
            .spawn((StackBundle::default(), activated, now, ChildOf(leaf)))
            .id();
        if let Some(retired) = request.retire_tab {
            let (mut visible, mut visited) = (retired, Vec::new());
            while !visited.contains(&visible) && visited.len() < 32 {
                visited.push(visible);
                let Ok(t) = transitions.get(visible) else {
                    break;
                };
                visible = t.outgoing;
            }
            let transition = Transition::from((visible, retired, transitions.get(retired).ok()));
            commands.entity(tab_e).insert(transition);
        } else if request.focus
            && let Some((prev, _)) = active_tabs
                .iter()
                .find(|(_, p)| p.parent() == request.space)
        {
            commands.entity(tab_e).insert(Transition::from(prev));
        }
        if let Some(prompt) = &request.content.pending_prompt {
            commands.entity(stack).insert(PendingPrompt(prompt.clone()));
        }
        let url = request
            .content
            .url
            .as_ref()
            .unwrap_or(&startup_url.0)
            .clone();
        page_open_requests.write(PageOpenRequest {
            target: PageOpenTarget::Stack(stack),
            url,
            request_id: None,
        });
    }
}
