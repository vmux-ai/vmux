use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::protocol::{AgentRequest, AgentRequestId, ProcessId};
use vmux_ecs::PageMetadata;
use vmux_ecs::agent::{AgentCommandResponse, AgentRequestInput, CommandOrigin};
use vmux_layout::AgentPaneDirection;
use vmux_layout::pane::{Pane, SpawnSeq};
use vmux_layout::settings::{
    FocusRingSettings, LayoutSettings, PaneSettings, SideSheetSettings, WindowSettings,
};
use vmux_layout::stack::Stack;
use vmux_layout::tab::Tab;
use vmux_setting::{AppSettings, BrowserSettings, ShortcutSettings, TerminalSettings};

use super::super::plugin::SpawnPlacedTerminal;
use super::{AgentRun, AgentRunPlugin, PlacementMode};
use crate::launch::TerminalLaunch;
use crate::{Terminal, TerminalReinputRequest, TerminalStackSpawnRequest};

mod execution;
mod targeting;

fn test_settings() -> AppSettings {
    AppSettings {
        browser: BrowserSettings {
            startup_url: "about:blank".to_string(),
            ..Default::default()
        },
        layout: LayoutSettings {
            radius: 0.0,
            window: WindowSettings { padding: 0.0 },
            pane: PaneSettings::default(),
            side_sheet: SideSheetSettings::default(),
            focus_ring: FocusRingSettings::default(),
        },
        shortcuts: ShortcutSettings::default(),
        terminal: None,
        auto_update: false,
        update_channel: Default::default(),
        agent: vmux_setting::AgentSettings::default(),
        spaces: Default::default(),
        projects: Default::default(),
        recording: Default::default(),
        editor: Default::default(),
        appearance: Default::default(),
    }
}

fn spawn_stack_in_pane(app: &mut App, pane: Entity, url: &str) -> Entity {
    let stack = app.world_mut().spawn((Stack::bundle(), ChildOf(pane))).id();
    app.world_mut().entity_mut(stack).insert(PageMetadata {
        url: url.to_string(),
        ..Default::default()
    });
    stack
}

#[derive(Resource, Default)]
struct NativeSpawns(Vec<(Entity, TerminalStackSpawnRequest)>);

struct PlacementFixture {
    app: App,
    directory: tempfile::TempDir,
    owner: Entity,
    process: ProcessId,
    pane: Entity,
}

impl PlacementFixture {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let mut app = App::new();
        let mut settings = test_settings();
        settings.terminal = Some(TerminalSettings {
            default_theme: "default".into(),
            themes: vec![
                serde_json::from_value(
                    serde_json::json!({ "name": "default", "shell": "/bin/sh" }),
                )
                .unwrap(),
            ],
            ..Default::default()
        });
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            AgentRunPlugin,
        ))
        .insert_resource(settings)
        .add_message::<AgentCommandResponse>()
        .add_message::<TerminalReinputRequest>()
        .init_resource::<NativeSpawns>()
        .add_observer(Self::receive);
        app.world_mut().spawn(crate::TerminalPlugin::manifest());
        let tab = app
            .world_mut()
            .spawn(Tab {
                name: "Test".into(),
                startup_dir: Some(directory.path().to_string_lossy().into_owned()),
            })
            .id();
        let pane = app
            .world_mut()
            .spawn((Pane::bundle(), SpawnSeq(1), ChildOf(tab)))
            .id();
        let stack = spawn_stack_in_pane(&mut app, pane, "vmux://sessions/test");
        let process = ProcessId::new();
        let owner = app
            .world_mut()
            .spawn((
                Terminal,
                process,
                TerminalLaunch {
                    command: "/bin/sh".into(),
                    args: Vec::new(),
                    cwd: directory.path().to_string_lossy().into_owned(),
                    env: Vec::new(),
                },
                ChildOf(stack),
            ))
            .id();
        app.update();
        Self {
            app,
            directory,
            owner,
            process,
            pane,
        }
    }

    fn receive(event: On<SpawnPlacedTerminal>, mut spawns: ResMut<NativeSpawns>) {
        spawns.0.push((event.stack, event.request.clone()));
    }

    fn request(&mut self, command: &str) -> AgentRequestId {
        let request_id = AgentRequestId::new();
        self.app.world_mut().write_message(AgentRequestInput {
            request_id,
            origin: CommandOrigin::User,
            request: AgentRequest::encode(&AgentRun {
                anchor: self.process,
                command: command.into(),
                direction: AgentPaneDirection::Right,
                focus: false,
                beside: None,
                mode: PlacementMode::Auto,
                terminal: None,
                done_marker: None,
            })
            .unwrap(),
        });
        request_id
    }
}
