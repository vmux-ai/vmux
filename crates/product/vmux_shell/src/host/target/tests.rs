use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::RunSystemOnce;
use vmux_api::ProcessId;
use vmux_api::target::TargetSpec;

use crate::active_pane::{ActiveStack, LocalActiveStackBundle};
use crate::pane::{Pane, PaneSplit, PaneSplitDirection};
use crate::protocol::{NodeId, NodeKind};
use crate::space::{Space, SpaceId};
use crate::stack::Stack;
use crate::tab::Tab;
use crate::target::{LayoutTargets, ResolvedLayoutTarget};

struct LayoutTargetFixture {
    app: App,
    work_space: Entity,
    play_space: Entity,
    tab_shell: Entity,
    tab_logs: Entity,
    pane_a: Entity,
    pane_b: Entity,
    pane_logs: Entity,
    stack_a1: Entity,
    stack_a2: Entity,
    stack_b: Entity,
    stack_logs: Entity,
    pid_a1: ProcessId,
    pid_a2: ProcessId,
    pid_b: ProcessId,
    pid_logs: ProcessId,
}

impl LayoutTargetFixture {
    fn new() -> Self {
        let mut app = App::new();
        let work_space = app
            .world_mut()
            .spawn((
                Space,
                SpaceId("work".into()),
                Name::new("Work"),
                vmux_ecs::Active,
            ))
            .id();
        let play_space = app
            .world_mut()
            .spawn((Space, SpaceId("play".into()), Name::new("Play")))
            .id();
        let tab_shell = app
            .world_mut()
            .spawn((
                Tab {
                    name: "shell".into(),
                    startup_dir: None,
                },
                vmux_ecs::Active,
                ChildOf(work_space),
            ))
            .id();
        let split = app
            .world_mut()
            .spawn((
                Pane,
                PaneSplit {
                    direction: PaneSplitDirection::Row,
                },
                ChildOf(tab_shell),
            ))
            .id();
        let pane_a = app.world_mut().spawn((Pane, ChildOf(split))).id();
        let pane_b = app.world_mut().spawn((Pane, ChildOf(split))).id();
        let stack_a1 = app
            .world_mut()
            .spawn((Stack::default(), ChildOf(pane_a)))
            .id();
        let stack_a2 = app
            .world_mut()
            .spawn((Stack::default(), ChildOf(pane_a)))
            .id();
        let stack_b = app
            .world_mut()
            .spawn((Stack::default(), ChildOf(pane_b)))
            .id();
        let pid_a1 = ProcessId::default();
        let pid_a2 = ProcessId::default();
        let pid_b = ProcessId::default();
        app.world_mut().spawn((pid_a1, ChildOf(stack_a1)));
        app.world_mut().spawn((pid_a2, ChildOf(stack_a2)));
        app.world_mut().spawn((pid_b, ChildOf(stack_b)));

        let tab_logs = app
            .world_mut()
            .spawn((
                Tab {
                    name: "logs".into(),
                    startup_dir: None,
                },
                ChildOf(work_space),
            ))
            .id();
        let pane_logs = app.world_mut().spawn((Pane, ChildOf(tab_logs))).id();
        let stack_logs = app
            .world_mut()
            .spawn((Stack::default(), ChildOf(pane_logs)))
            .id();
        let pid_logs = ProcessId::default();
        app.world_mut().spawn((pid_logs, ChildOf(stack_logs)));

        let play_tab = app
            .world_mut()
            .spawn((
                Tab {
                    name: "scratch".into(),
                    startup_dir: None,
                },
                ChildOf(play_space),
            ))
            .id();
        let play_pane = app.world_mut().spawn((Pane, ChildOf(play_tab))).id();
        let play_stack = app
            .world_mut()
            .spawn((Stack::default(), ChildOf(play_pane)))
            .id();
        app.world_mut()
            .spawn((ProcessId::default(), ChildOf(play_stack)));

        app.world_mut()
            .spawn(LocalActiveStackBundle::from(ActiveStack {
                tab: Some(tab_shell),
                pane: Some(pane_a),
                stack: Some(stack_a1),
            }));
        Self {
            app,
            work_space,
            play_space,
            tab_shell,
            tab_logs,
            pane_a,
            pane_b,
            pane_logs,
            stack_a1,
            stack_a2,
            stack_b,
            stack_logs,
            pid_a1,
            pid_a2,
            pid_b,
            pid_logs,
        }
    }

    fn resolve(&mut self, raw: &str, require_active: bool) -> Result<ResolvedLayoutTarget, String> {
        let spec = TargetSpec::try_from(raw).map_err(|error| error.to_string())?;
        self.app
            .world_mut()
            .run_system_once(move |targets: LayoutTargets| {
                if require_active {
                    targets.resolve_in_active_space(&spec, None)
                } else {
                    targets.resolve(&spec, None)
                }
            })
            .unwrap()
            .map_err(String::from)
    }
}

#[test]
fn resolves_space_window_pane_stack_and_process_from_canonical_ecs() {
    let mut fixture = LayoutTargetFixture::new();

    let by_index = fixture.resolve("Work:0.1", false).unwrap();
    assert_eq!(by_index.space, Some(fixture.work_space));
    assert_eq!(by_index.space_id.as_deref(), Some("work"));
    assert_eq!(by_index.tab, Some(fixture.tab_shell));
    assert_eq!(by_index.tab_index, Some(1));
    assert_eq!(by_index.pane, Some(fixture.pane_b));
    assert_eq!(by_index.stack, Some(fixture.stack_b));
    assert_eq!(by_index.process_id, Some(fixture.pid_b));

    let by_name = fixture.resolve(":logs", false).unwrap();
    assert_eq!(by_name.tab, Some(fixture.tab_logs));
    assert_eq!(by_name.tab_index, Some(2));
    assert_eq!(by_name.pane, Some(fixture.pane_logs));
    assert_eq!(by_name.process_id, Some(fixture.pid_logs));

    let pane_id = NodeId(NodeKind::Pane, fixture.pane_logs.to_bits()).to_string();
    let standalone_pane = fixture.resolve(&pane_id, false).unwrap();
    assert_eq!(standalone_pane.tab, Some(fixture.tab_logs));
    assert_eq!(standalone_pane.tab_index, Some(2));
    assert_eq!(standalone_pane.pane, Some(fixture.pane_logs));
    assert_eq!(standalone_pane.process_id, Some(fixture.pid_logs));

    let stack_id = NodeId(NodeKind::Stack, fixture.stack_logs.to_bits()).to_string();
    let standalone_stack = fixture.resolve(&stack_id, false).unwrap();
    assert_eq!(standalone_stack.tab, Some(fixture.tab_logs));
    assert_eq!(standalone_stack.stack, Some(fixture.stack_logs));
    assert_eq!(standalone_stack.process_id, Some(fixture.pid_logs));

    let explicit_stack_id = NodeId(NodeKind::Stack, fixture.stack_a2.to_bits()).to_string();
    let explicit_stack = fixture.resolve(&explicit_stack_id, false).unwrap();
    assert_eq!(explicit_stack.pane, Some(fixture.pane_a));
    assert_eq!(explicit_stack.stack, Some(fixture.stack_a2));
    assert_eq!(explicit_stack.process_id, Some(fixture.pid_a2));

    let by_pid = fixture.resolve(&fixture.pid_a1.to_string(), false).unwrap();
    assert_eq!(by_pid.pane, Some(fixture.pane_a));
    assert_eq!(by_pid.stack, Some(fixture.stack_a1));
    assert_eq!(by_pid.process_id, Some(fixture.pid_a1));

    let inactive_ok = fixture.resolve("Play", false).unwrap();
    assert_eq!(inactive_ok.space, Some(fixture.play_space));
    assert_eq!(inactive_ok.space_id.as_deref(), Some("play"));

    let inactive_err = fixture.resolve("Play", true).unwrap_err();
    assert!(inactive_err.contains("not active"));

    assert!(fixture.resolve("missing:0.0", false).is_err());
    assert!(fixture.resolve("Work:5.0", false).is_err());
    assert!(fixture.resolve("Work:0.9", false).is_err());
}
