use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::protocol::{AgentPayload, AgentRequest, AgentRequestId, ProcessId};
use vmux_contract::AgentPaneDirection;
use vmux_contract::agent::{
    AgentCommandResponse, AgentRequestDispatchPlugin, AgentRequestInput, CommandOrigin,
};
use vmux_contract::layout::pane::{PaneBundle, SpawnSeq};
use vmux_contract::layout::stack::StackBundle;
use vmux_contract::layout::tab::Tab;
use vmux_ecs::PageMetadata;

use super::super::plugin::SpawnPlacedTerminal;
use super::super::plugin::attach::test_placement::TestPlacementPlugin;
use super::{AgentRun, AgentRunPlugin, PlacementMode};
use crate::launch::TerminalLaunch;
use crate::settings::TerminalSettings;
use crate::{Terminal, TerminalReinputRequest, TerminalStackSpawnRequest};
use vmux_test::TestTempDir;

mod execution;
mod targeting;

fn test_settings() -> TerminalSettings {
    TerminalSettings::default()
}

fn spawn_stack_in_pane(app: &mut App, pane: Entity, url: &str) -> Entity {
    let stack = app
        .world_mut()
        .spawn((StackBundle::default(), ChildOf(pane)))
        .id();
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
    directory: TestTempDir,
    owner: Entity,
    process: ProcessId,
    pane: Entity,
}

impl PlacementFixture {
    fn new() -> Self {
        let directory = TestTempDir::new("vmux-agent-run").unwrap();
        let mut app = App::new();
        let settings = TerminalSettings {
            default_theme: "default".into(),
            themes: vec![
                serde_json::from_value(
                    serde_json::json!({ "name": "default", "shell": "/bin/sh" }),
                )
                .unwrap(),
            ],
            ..Default::default()
        };
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            AgentRequestDispatchPlugin,
            TestPlacementPlugin,
            AgentRunPlugin,
        ))
        .add_message::<AgentCommandResponse>()
        .add_message::<TerminalReinputRequest>()
        .init_resource::<NativeSpawns>()
        .add_observer(Self::receive);
        app.world_mut().spawn(settings);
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
            .spawn((PaneBundle::default(), SpawnSeq(1), ChildOf(tab)))
            .id();
        let stack = spawn_stack_in_pane(&mut app, pane, "vmux://sessions/test");
        let process = ProcessId::default();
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
            request: AgentRequest::try_from(AgentPayload(&AgentRun {
                anchor: Some(self.process),
                command: command.into(),
                direction: AgentPaneDirection::Right,
                focus: false,
                beside: None,
                mode: PlacementMode::Auto,
                terminal: None,
                target: None,
                done_marker: None,
            }))
            .unwrap(),
        });
        request_id
    }
}
