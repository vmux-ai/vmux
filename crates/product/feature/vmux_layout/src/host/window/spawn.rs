use crate::{
    TabLayoutSpawnRequest,
    host::command::LayoutRequestSet,
    pane::{Pane, PaneBundle, PaneSplit, PaneSplitDirection},
    settings::LayoutSettings,
    stack::Stack,
    tab::Tab,
};
use bevy::ecs::system::Commands;
use bevy::prelude::*;
use bevy_cef::prelude::HostWindow;
use vmux_ecs::{
    Active, EffectiveStartupUrl, PageOpenRequest, PageOpenSet, PageOpenTarget, PendingPrompt,
};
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
    mut reader: MessageReader<TabLayoutSpawnRequest>,
    mut page_open_requests: MessageWriter<PageOpenRequest>,
    spaces: Query<&EffectiveStartupUrl, With<crate::space::Space>>,
    active_tabs: Query<(Entity, &ChildOf), (With<Tab>, With<Active>)>,
    projection: crate::presentation::Projection,
    transitions: Query<&crate::presentation::Transition>,
    settings: Query<&LayoutSettings>,
    mut commands: Commands,
) {
    let gap_px = settings
        .iter()
        .next()
        .map_or(crate::event::PANE_GAP_PX, |settings| settings.pane.gap);
    let gap = PaneSplitDirection::Row.gaps(gap_px);
    for request in reader.read() {
        let Ok(startup_url) = spaces.get(request.space) else {
            continue;
        };
        let previous = request.focus.then(|| {
            active_tabs
                .iter()
                .find(|(_, parent)| parent.parent() == request.space)
                .map(|(tab, _)| tab)
        });
        let startup_dir = request
            .startup_dir
            .as_ref()
            .and_then(|dir| dir.canonicalize().ok())
            .filter(|dir| dir.is_dir())
            .and_then(|dir| dir.to_str().map(str::to_string));
        let activated = if request.focus {
            LastActivatedAt::now()
        } else {
            LastActivatedAt(0)
        };
        let tab_e = commands
            .spawn((
                Tab::bundle(),
                activated,
                CreatedAt::now(),
                ChildOf(request.space),
            ))
            .insert(Tab {
                name: request.name.clone().unwrap_or_default(),
                startup_dir,
            })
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
                Node {
                    flex_grow: 1.0,
                    flex_basis: Val::Px(0.0),
                    min_height: Val::Px(0.0),
                    column_gap: gap.column_gap,
                    row_gap: gap.row_gap,
                    ..default()
                },
                ChildOf(tab_e),
            ))
            .id();
        let leaf = commands
            .spawn((PaneBundle::default(), activated, ChildOf(split_root)))
            .id();
        let stack = commands
            .spawn((Stack::bundle(), activated, CreatedAt::now(), ChildOf(leaf)))
            .id();
        if let Some(retired) = request.retire_tab {
            let visible = projection.retained(retired).unwrap_or(retired);
            let pending = transitions.get(retired).ok();
            commands
                .entity(tab_e)
                .insert(crate::presentation::Transition::retiring(
                    visible, retired, pending,
                ));
        } else if let Some(Some(previous)) = previous {
            commands
                .entity(tab_e)
                .insert(crate::presentation::Transition::retain(previous));
        }
        if let Some(prompt) = &request.content.pending_prompt {
            commands.entity(stack).insert(PendingPrompt(prompt.clone()));
        }
        let url = request
            .content
            .url
            .clone()
            .unwrap_or_else(|| startup_url.0.clone());
        page_open_requests.write(PageOpenRequest {
            target: PageOpenTarget::Stack(stack),
            url,
            request_id: None,
        });
    }
}
