use crate::{
    TabLayoutSpawnRequest,
    host::command::LayoutRequestSet,
    pane::{Pane, PaneBundle, PaneSplit, PaneSplitDirection},
    settings::LayoutSettings,
    stack::Stack,
    tab::Tab,
};
use bevy::ecs::system::{Commands, SystemParam};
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

#[derive(Clone, Copy)]
pub(in crate::host) struct TabScaffold {
    pub(in crate::host) tab: Entity,
    pub(in crate::host) pane: Entity,
    pub(in crate::host) stack: Entity,
}

#[derive(SystemParam)]
pub(in crate::host) struct TabSpawner<'w, 's> {
    settings: Option<Res<'w, LayoutSettings>>,
    commands: Commands<'w, 's>,
}

impl TabSpawner<'_, '_> {
    pub(in crate::host) fn gap_px(&self) -> f32 {
        self.settings
            .as_deref()
            .map_or(crate::event::PANE_GAP_PX, |settings| settings.pane.gap)
    }

    pub(in crate::host) fn spawn(
        &mut self,
        space: Entity,
        primary_window: Entity,
        gap_px: f32,
    ) -> TabScaffold {
        let tab = self
            .commands
            .spawn((
                Tab::bundle(),
                LastActivatedAt::now(),
                CreatedAt::now(),
                ChildOf(space),
            ))
            .id();

        let gap = PaneSplitDirection::Row.gaps(gap_px);
        let split_root = self
            .commands
            .spawn((
                Pane,
                PaneSplit {
                    direction: PaneSplitDirection::Row,
                },
                HostWindow(primary_window),
                super::WindowHost(primary_window),
                Transform::default(),
                Node {
                    flex_grow: 1.0,
                    flex_basis: Val::Px(0.0),
                    min_height: Val::Px(0.0),
                    column_gap: gap.column_gap,
                    row_gap: gap.row_gap,
                    ..default()
                },
                ChildOf(tab),
            ))
            .id();

        let pane = self
            .commands
            .spawn((
                PaneBundle::default(),
                LastActivatedAt::now(),
                ChildOf(split_root),
            ))
            .id();

        let stack = self
            .commands
            .spawn((
                Stack::bundle(),
                LastActivatedAt::now(),
                CreatedAt::now(),
                ChildOf(pane),
            ))
            .id();

        TabScaffold { tab, pane, stack }
    }
}

fn spawn(
    mut reader: MessageReader<TabLayoutSpawnRequest>,
    mut page_open_requests: MessageWriter<PageOpenRequest>,
    spaces: Query<&EffectiveStartupUrl, With<crate::space::Space>>,
    active_tabs: Query<(Entity, &ChildOf), (With<Tab>, With<Active>)>,
    projection: crate::presentation::Projection,
    transitions: Query<&crate::presentation::Transition>,
    mut tabs: TabSpawner,
) {
    let gap_px = tabs.gap_px();
    for request in reader.read() {
        let Ok(startup_url) = spaces.get(request.space) else {
            continue;
        };
        let previous = request
            .focus
            .then(|| {
                active_tabs
                    .iter()
                    .find(|(_, parent)| parent.parent() == request.space)
                    .map(|(tab, _)| tab)
            })
            .flatten();
        let startup_dir = request
            .startup_dir
            .as_ref()
            .and_then(|startup_dir| startup_dir.canonicalize().ok())
            .filter(|startup_dir| startup_dir.is_dir())
            .and_then(|startup_dir| startup_dir.to_str().map(str::to_string));
        let TabScaffold {
            tab: tab_e,
            pane: leaf,
            stack,
        } = tabs.spawn(request.space, request.primary_window, gap_px);
        tabs.commands.entity(tab_e).insert(Tab {
            name: request.name.clone().unwrap_or_default(),
            startup_dir,
        });
        if let Some(retired) = request.retire_tab {
            let visible = projection.retained(retired).unwrap_or(retired);
            let pending = transitions.get(retired).ok();
            tabs.commands
                .entity(tab_e)
                .insert(crate::presentation::Transition::retiring(
                    visible, retired, pending,
                ));
        } else if let Some(previous) = previous {
            tabs.commands
                .entity(tab_e)
                .insert(crate::presentation::Transition::retain(previous));
        }
        if !request.focus {
            tabs.commands.entity(tab_e).insert(LastActivatedAt(0));
            tabs.commands.entity(leaf).insert(LastActivatedAt(0));
            tabs.commands.entity(stack).insert(LastActivatedAt(0));
        }
        if let Some(prompt) = &request.content.pending_prompt {
            tabs.commands
                .entity(stack)
                .insert(PendingPrompt(prompt.clone()));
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
