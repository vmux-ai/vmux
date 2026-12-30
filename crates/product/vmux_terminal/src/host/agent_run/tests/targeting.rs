use std::{env, fs, process};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::open_target::PaneDirection;
use vmux_api::protocol::ProcessId;
use vmux_contract::layout::LayoutContractPlugin;
use vmux_contract::layout::pane::{
    Pane, PlaceStackRequest, PlacementCommitSet, SpawnCounter, SpawnSeq, StackPlaced,
};
use vmux_contract::layout::stack::StackBundle;
use vmux_contract::layout::tab::Tab;
use vmux_ecs::{LastActivatedAt, PageMetadata};

use super::super::targeting::{
    ActivateRunCandidate, AgentTerminalRegion, CollectBucketPanes, CollectRunCandidates,
    RunBucketPanes, RunCandidates, RunTerminalCandidate, TouchPaneSpawnSeq,
};
use super::spawn_stack_in_pane;
use crate::host::plugin::attach::test_placement::TestPlacementPlugin;
use crate::launch::TerminalLaunch;
use crate::{AgentRunTerminal, Terminal};

#[test]
fn run_terminal_candidates_fail_closed_when_agent_tab_missing() {
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin));

    let tab = app.world_mut().spawn(Tab::default()).id();
    let terminal_pane = app
        .world_mut()
        .spawn((Pane, SpawnSeq(7), ChildOf(tab)))
        .id();
    let stack = app
        .world_mut()
        .spawn((StackBundle::default(), ChildOf(terminal_pane)))
        .id();
    let desired_cwd = env::temp_dir();
    app.world_mut().spawn((
        Terminal,
        ProcessId::default(),
        AgentRunTerminal,
        TerminalLaunch {
            command: "/bin/zsh".to_string(),
            args: vec![],
            cwd: desired_cwd.to_string_lossy().into_owned(),
            env: vec![],
        },
        ChildOf(stack),
    ));
    let agent_pane = app.world_mut().spawn((Pane, SpawnSeq(9))).id();
    let operation = app.world_mut().spawn_empty().id();

    CollectRunCandidates {
        operation,
        agent_pane,
        desired_cwd,
    }
    .apply(app.world_mut());

    assert!(
        app.world()
            .get::<RunCandidates>(operation)
            .unwrap()
            .0
            .is_empty(),
        "unresolved agent tab must not match terminals from other tabs"
    );
}

#[test]
fn run_terminal_candidates_require_agent_run_marker() {
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin));
    let tab = app.world_mut().spawn(Tab::default()).id();
    let agent_pane = app
        .world_mut()
        .spawn((Pane, SpawnSeq(1), ChildOf(tab)))
        .id();
    let desired_cwd = env::temp_dir();
    let agent_pid = ProcessId::default();
    let user_pid = ProcessId::default();
    let mut agent_terminal = None;
    for (sequence, pid, agent_run) in [(2, agent_pid, true), (3, user_pid, false)] {
        let pane = app
            .world_mut()
            .spawn((Pane, SpawnSeq(sequence), ChildOf(tab)))
            .id();
        let stack = app
            .world_mut()
            .spawn((StackBundle::default(), ChildOf(pane)))
            .id();
        let terminal = app
            .world_mut()
            .spawn((
                Terminal,
                pid,
                TerminalLaunch {
                    command: "/bin/zsh".to_string(),
                    args: vec![],
                    cwd: desired_cwd.to_string_lossy().into_owned(),
                    env: vec![],
                },
                ChildOf(stack),
            ))
            .id();
        if agent_run {
            app.world_mut()
                .entity_mut(terminal)
                .insert(AgentRunTerminal);
            agent_terminal = Some(terminal);
        }
    }
    let operation = app.world_mut().spawn_empty().id();

    CollectRunCandidates {
        operation,
        agent_pane,
        desired_cwd,
    }
    .apply(app.world_mut());

    let candidates = &app.world().get::<RunCandidates>(operation).unwrap().0;
    assert_eq!(candidates.len(), 1);
    assert_eq!(candidates[0].pid, agent_pid);
    assert_eq!(candidates[0].terminal, agent_terminal.unwrap());
}

#[test]
fn run_terminal_candidates_exclude_stale_launch_cwd() {
    let current = env::temp_dir().join(format!("vmux-current-candidate-{}", process::id()));
    let stale = env::temp_dir().join(format!("vmux-stale-candidate-{}", process::id()));
    fs::create_dir_all(&current).unwrap();
    fs::create_dir_all(&stale).unwrap();
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin));
    let tab = app.world_mut().spawn(Tab::default()).id();
    let agent_pane = app
        .world_mut()
        .spawn((Pane, SpawnSeq(1), ChildOf(tab)))
        .id();
    let current_pane = app
        .world_mut()
        .spawn((Pane, SpawnSeq(2), ChildOf(tab)))
        .id();
    let current_stack = app
        .world_mut()
        .spawn((StackBundle::default(), ChildOf(current_pane)))
        .id();
    let current_pid = ProcessId::default();
    app.world_mut().spawn((
        Terminal,
        current_pid,
        AgentRunTerminal,
        TerminalLaunch {
            command: "/bin/zsh".into(),
            args: vec![],
            cwd: current.to_string_lossy().into_owned(),
            env: vec![],
        },
        ChildOf(current_stack),
    ));
    let stale_pane = app
        .world_mut()
        .spawn((Pane, SpawnSeq(3), ChildOf(tab)))
        .id();
    let stale_stack = app
        .world_mut()
        .spawn((StackBundle::default(), ChildOf(stale_pane)))
        .id();
    app.world_mut().spawn((
        Terminal,
        ProcessId::default(),
        AgentRunTerminal,
        TerminalLaunch {
            command: "/bin/zsh".into(),
            args: vec![],
            cwd: stale.to_string_lossy().into_owned(),
            env: vec![],
        },
        ChildOf(stale_stack),
    ));
    let operation = app.world_mut().spawn_empty().id();
    CollectRunCandidates {
        operation,
        agent_pane,
        desired_cwd: current.clone(),
    }
    .apply(app.world_mut());

    let candidates = &app.world().get::<RunCandidates>(operation).unwrap().0;
    assert_eq!(candidates.len(), 1);
    assert_eq!(candidates[0].pid, current_pid);
    let _ = fs::remove_dir_all(&stale);
    let _ = fs::remove_dir_all(&current);
}

#[test]
fn run_terminal_bucket_panes_include_pure_terminal_layout_panes() {
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin));
    app.world_mut().spawn(crate::TerminalPlugin::manifest());

    let tab = app.world_mut().spawn(Tab::default()).id();
    let agent_pane = app
        .world_mut()
        .spawn((Pane, SpawnSeq(1), ChildOf(tab)))
        .id();
    let terminal_pane = app
        .world_mut()
        .spawn((Pane, SpawnSeq(3), ChildOf(tab)))
        .id();
    spawn_stack_in_pane(&mut app, terminal_pane, "vmux://terminal/68001");
    let file_pane = app
        .world_mut()
        .spawn((Pane, SpawnSeq(9), ChildOf(tab)))
        .id();
    spawn_stack_in_pane(&mut app, file_pane, "file:///repo/src/plugin.rs");

    let operation = app.world_mut().spawn_empty().id();
    CollectBucketPanes {
        operation,
        agent_pane,
    }
    .apply(app.world_mut());

    assert_eq!(
        app.world().get::<RunBucketPanes>(operation).unwrap().panes,
        vec![terminal_pane]
    );
}

#[derive(Resource)]
struct ReusedRunPaneTouchInput {
    pane: Entity,
}

fn touch_reused_run_pane_spawn_seq(input: Res<ReusedRunPaneTouchInput>, mut commands: Commands) {
    commands.queue(TouchPaneSpawnSeq(input.pane));
}

#[test]
fn reusable_run_pane_touch_refreshes_spawn_seq() {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        LayoutContractPlugin,
    ))
    .add_systems(Update, touch_reused_run_pane_spawn_seq);

    let reused = app.world_mut().spawn((Pane, SpawnSeq(2))).id();
    app.world_mut().spawn(SpawnCounter::default());
    app.world_mut().spawn((Pane, SpawnSeq(10)));
    app.insert_resource(ReusedRunPaneTouchInput { pane: reused });
    app.update();

    assert_eq!(app.world().get::<SpawnSeq>(reused).unwrap().0, 11);
}

#[derive(Resource)]
struct SplitRunPaneInput {
    pane: Entity,
}

#[derive(Resource, Default)]
struct SplitRunPaneOutput(Option<Entity>);

fn split_run_pane(input: Res<SplitRunPaneInput>, mut commands: Commands) {
    let stack = commands
        .spawn((StackBundle::default(), LastActivatedAt(0)))
        .insert(PageMetadata {
            url: crate::TerminalPlugin::url().into(),
            ..Default::default()
        })
        .id();
    let operation = commands
        .spawn(vmux_ecs::OperationBundle::try_new("test.run.split").unwrap())
        .id();
    commands.trigger(PlaceStackRequest {
        operation,
        stack,
        anchor: input.pane,
        url: crate::TerminalPlugin::url().into(),
        direction: Some(PaneDirection::Bottom),
        automatic: false,
        primary_anchor: false,
        focus: false,
    });
}

fn split_run_placed(
    event: On<StackPlaced>,
    mut out: ResMut<SplitRunPaneOutput>,
    mut commands: Commands,
) {
    out.0 = event.result.as_ref().ok().copied();
    commands.entity(event.operation).despawn();
}

#[test]
fn split_run_pane_becomes_newest_for_followup_placement() {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        LayoutContractPlugin,
    ))
    .init_resource::<SplitRunPaneOutput>()
    .add_plugins(TestPlacementPlugin)
    .add_observer(split_run_placed)
    .add_systems(Update, split_run_pane.before(PlacementCommitSet));

    let tab = app
        .world_mut()
        .spawn((Tab::default(), LastActivatedAt(1)))
        .id();
    let browser_pane = app
        .world_mut()
        .spawn((Pane, SpawnSeq(10), ChildOf(tab)))
        .id();
    app.world_mut().spawn(SpawnCounter::default());
    let browser_stack = app
        .world_mut()
        .spawn((StackBundle::default(), ChildOf(browser_pane)))
        .id();
    app.world_mut()
        .entity_mut(browser_stack)
        .insert(PageMetadata {
            url: "https://news.ycombinator.com".into(),
            ..Default::default()
        });
    app.insert_resource(SplitRunPaneInput { pane: browser_pane });

    app.update();

    let terminal_pane = app.world().resource::<SplitRunPaneOutput>().0.unwrap();
    let seq = app
        .world()
        .get::<SpawnSeq>(terminal_pane)
        .expect("split run target gets fresh spawn seq")
        .0;
    assert!(seq > 10, "split run target must become newest");
}

#[test]
fn run_reuses_existing_terminal_when_region_cache_is_empty() {
    let terminal = ProcessId::default();
    let agent_pane = Entity::from_bits(10);
    let terminal_pane = Entity::from_bits(20);
    let region = AgentTerminalRegion::default();
    let candidates = [RunTerminalCandidate {
        terminal: Entity::from_bits(19),
        pid: terminal,
        stack: Entity::from_bits(21),
        pane: terminal_pane,
        pane_spawn_seq: 7,
    }];

    let picked = RunTerminalCandidate::try_from((&region, agent_pane, &candidates[..])).unwrap();

    assert_eq!(picked.pid, terminal);
    assert_eq!(picked.pane, terminal_pane);
}

#[test]
fn run_reuses_cached_terminal_before_newer_terminal_candidates() {
    let cached = ProcessId::default();
    let newer = ProcessId::default();
    let agent_pane = Entity::from_bits(10);
    let cached_pane = Entity::from_bits(20);
    let newer_pane = Entity::from_bits(30);
    let region = AgentTerminalRegion {
        run_terminal: Some(cached),
        run_pane: Some(cached_pane),
    };
    let candidates = [
        RunTerminalCandidate {
            terminal: Entity::from_bits(19),
            pid: cached,
            stack: Entity::from_bits(21),
            pane: cached_pane,
            pane_spawn_seq: 3,
        },
        RunTerminalCandidate {
            terminal: Entity::from_bits(29),
            pid: newer,
            stack: Entity::from_bits(31),
            pane: newer_pane,
            pane_spawn_seq: 9,
        },
    ];

    let picked = RunTerminalCandidate::try_from((&region, agent_pane, &candidates[..])).unwrap();

    assert_eq!(picked.pid, cached);
    assert_eq!(picked.pane, cached_pane);
}

#[derive(Resource)]
struct ReusedRunTerminalFocusInput {
    candidate: RunTerminalCandidate,
}

fn focus_reused_run(input: Res<ReusedRunTerminalFocusInput>, mut commands: Commands) {
    commands.queue(ActivateRunCandidate(input.candidate));
}

#[test]
fn reused_run_terminal_focus_activates_stack_pane_and_tab() {
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
        .add_systems(Update, focus_reused_run);
    let tab = app
        .world_mut()
        .spawn((Tab::default(), LastActivatedAt(1)))
        .id();
    let pane = app
        .world_mut()
        .spawn((Pane, SpawnSeq(7), LastActivatedAt(2), ChildOf(tab)))
        .id();
    let stack = app
        .world_mut()
        .spawn((StackBundle::default(), LastActivatedAt(3), ChildOf(pane)))
        .id();
    app.insert_resource(ReusedRunTerminalFocusInput {
        candidate: RunTerminalCandidate {
            terminal: Entity::from_bits(4),
            pid: ProcessId::default(),
            stack,
            pane,
            pane_spawn_seq: 7,
        },
    });

    app.update();

    assert!(app.world().get::<LastActivatedAt>(tab).unwrap().0 > 1);
    assert!(app.world().get::<LastActivatedAt>(pane).unwrap().0 > 2);
    assert!(app.world().get::<LastActivatedAt>(stack).unwrap().0 > 3);
}

#[test]
fn split_run_stacks_into_cached_terminal_bucket_pane() {
    let terminal = ProcessId::default();
    let agent_pane = Entity::from_bits(10);
    let terminal_pane = Entity::from_bits(20);
    let region = AgentTerminalRegion {
        run_pane: Some(terminal_pane),
        ..Default::default()
    };
    let candidates = [RunTerminalCandidate {
        terminal: Entity::from_bits(19),
        pid: terminal,
        stack: Entity::from_bits(21),
        pane: terminal_pane,
        pane_spawn_seq: 7,
    }];

    assert_eq!(
        RunTerminalCandidate::try_from((&region, agent_pane, &candidates[..]))
            .ok()
            .map(|candidate| candidate.pane)
            .or_else(|| region.run_pane.filter(|pane| *pane != agent_pane)),
        Some(terminal_pane)
    );
}

#[test]
fn split_run_keeps_cached_terminal_bucket_after_process_exits() {
    let agent_pane = Entity::from_bits(10);
    let terminal_pane = Entity::from_bits(20);
    let region = AgentTerminalRegion {
        run_pane: Some(terminal_pane),
        ..Default::default()
    };
    let candidates = [];

    assert_eq!(
        RunTerminalCandidate::try_from((&region, agent_pane, &candidates[..]))
            .ok()
            .map(|candidate| candidate.pane)
            .or_else(|| region.run_pane.filter(|pane| *pane != agent_pane)),
        Some(terminal_pane)
    );
}
