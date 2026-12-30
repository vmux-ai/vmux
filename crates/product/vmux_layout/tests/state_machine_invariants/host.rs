use std::time::Duration;

use bevy_app::TaskPoolPlugin;
use bevy_ecs::prelude::*;
use bevy_input::ButtonInput;
use bevy_input::keyboard::KeyCode;
use bevy_time::TimePlugin;
use bevy_window::PrimaryWindow;
use vmux_api::open_target::{PaneDirection, PaneOpenMode, PaneTarget};
use vmux_contract::agent::AgentRequestDispatchPlugin;
use vmux_ecs::input::PointerUpdated;
use vmux_ecs::{Active, LastActivatedAt, PageOpenRequest};
use vmux_flex::FlexPlugin;
use vmux_layout::pane::{
    ApplyLayoutPresetRequest, ArrangeRequest, BreakPaneRequest, CloseRequest, DisplayPanesRequest,
    FocusRequest, JoinPaneRequest, MovePaneRequest, NextLayoutPresetRequest, OpenRequest,
    PaneArrangement, PaneLayoutPreset, PanePlugin, ResizeRequest, ToggleSynchronizePanesRequest,
    ToggleZoomRequest, Zoomed,
};
use vmux_layout::settings::LayoutSettings;
use vmux_layout::space::Space;
use vmux_layout::stack::{CloseStackRequest, StackBundle};
use vmux_layout::tab::{Tab, TabBundle};
use vmux_layout::{
    Feature, LauncherDismissRequest, LayoutPlugin, OpenBesideRequest, Pane, PaneBundle, PaneSplit,
};
use vmux_manifest::RegistryPlugin;
use vmux_manifest::command::CommandRuntimePlugin;
use vmux_manifest::manifest::ManifestPlugin;
use vmux_test::{App, ScheduleAmbiguityPlugin};

use super::invariants::{
    assert_pane_topology_invariants, assert_tree_symmetry_and_acyclicity, collect_subtree,
};
use super::{SplitMix64, TraceCtx};

fn build_host_app() -> (App, Entity) {
    let mut harness = App::new(1_700_000_000_000)
        .with_plugin(ScheduleAmbiguityPlugin::IGNORE)
        .with_plugins((
            TaskPoolPlugin::default(),
            TimePlugin,
            FlexPlugin,
            AgentRequestDispatchPlugin,
            RegistryPlugin,
            ManifestPlugin::new(Feature::MANIFEST),
            CommandRuntimePlugin,
            LayoutPlugin { runtime: false },
            PanePlugin,
        ));
    harness
        .app
        .init_resource::<ButtonInput<KeyCode>>()
        .add_message::<PointerUpdated>()
        .add_message::<PageOpenRequest>()
        .add_message::<CloseStackRequest>()
        .add_message::<LauncherDismissRequest>()
        .add_message::<OpenBesideRequest>();
    harness.app.world_mut().spawn(LayoutSettings::default());
    harness.app.world_mut().spawn(PrimaryWindow);
    let space = harness.app.world_mut().spawn((Space, Active)).id();
    for idx in 0..2 {
        let mut cmd = harness.app.world_mut().spawn((
            TabBundle::default(),
            LastActivatedAt(idx + 1),
            ChildOf(space),
        ));
        if idx == 0 {
            cmd.insert(Active);
        }
        let tab = cmd.id();
        let pane = harness
            .app
            .world_mut()
            .spawn((
                PaneBundle::default(),
                LastActivatedAt(idx + 1),
                ChildOf(tab),
            ))
            .id();
        harness.app.world_mut().spawn((
            StackBundle::default(),
            LastActivatedAt(idx + 1),
            ChildOf(pane),
        ));
    }
    harness.update();
    (harness, space)
}

fn assert_host_invariants(world: &mut World, space: Entity, ctx: &TraceCtx) {
    assert_tree_symmetry_and_acyclicity(world, ctx);
    let tabs: Vec<Entity> = {
        let mut q = world.query_filtered::<Entity, With<Tab>>();
        q.iter(world).collect()
    };
    assert_pane_topology_invariants(world, &tabs, ctx);
    let zoomed_tabs: Vec<(Entity, Entity, Vec<Entity>)> = {
        let mut q = world.query_filtered::<(Entity, &Zoomed), With<Tab>>();
        q.iter(world)
            .map(|(tab, zoomed)| (tab, zoomed.leaf, zoomed.hidden.clone()))
            .collect()
    };
    for (tab, leaf, hidden) in zoomed_tabs {
        ctx.check(
            world.get::<Pane>(leaf).is_some() && world.get::<PaneSplit>(leaf).is_none(),
            format!("Zoomed tab {tab:?} references invalid/dead leaf {leaf:?}"),
        );
        for h in hidden {
            ctx.check(
                world.get_entity(h).is_ok(),
                format!("Zoomed tab {tab:?} references dead hidden entity {h:?}"),
            );
        }
    }
    let active_tabs: Vec<Entity> = {
        let mut q = world.query_filtered::<Entity, (With<Tab>, With<Active>)>();
        q.iter(world).collect()
    };
    ctx.check(
        active_tabs.len() <= 1,
        format!("space {space:?} has {} Active tabs", active_tabs.len()),
    );
    let _ = world
        .resource_mut::<Messages<PageOpenRequest>>()
        .drain()
        .count();
    let _ = world
        .resource_mut::<Messages<CloseStackRequest>>()
        .drain()
        .count();
}

fn run_host_trace(seed: u64, steps: usize) {
    let directions = [
        PaneDirection::Left,
        PaneDirection::Right,
        PaneDirection::Top,
        PaneDirection::Bottom,
    ];
    let arrangements = [
        PaneArrangement::SwapPrevious,
        PaneArrangement::SwapNext,
        PaneArrangement::RotateForward,
        PaneArrangement::RotateBackward,
        PaneArrangement::MirrorAuto,
        PaneArrangement::MirrorHorizontal,
        PaneArrangement::MirrorVertical,
    ];
    let presets = [
        PaneLayoutPreset::EvenHorizontal,
        PaneLayoutPreset::EvenVertical,
        PaneLayoutPreset::MainHorizontal,
        PaneLayoutPreset::MainVertical,
        PaneLayoutPreset::Tiled,
    ];

    let mut rng = SplitMix64::new(seed);
    let (mut harness, space) = build_host_app();
    let mut ctx = TraceCtx::new(seed);
    for step in 0..steps {
        let leaf_count = harness
            .app
            .world_mut()
            .query_filtered::<Entity, (With<Pane>, Without<PaneSplit>)>()
            .iter(harness.app.world())
            .count();
        match rng.next_usize(12) {
            0 | 1 if leaf_count < 12 => {
                let direction = directions[rng.next_usize(directions.len())];
                let target = if rng.next_bool() {
                    PaneTarget::NewSplit
                } else {
                    PaneTarget::Existing
                };
                let mode = if rng.next_bool() {
                    PaneOpenMode::NewStack
                } else {
                    PaneOpenMode::InPlace
                };
                harness.app.world_mut().write_message(OpenRequest {
                    direction,
                    target,
                    mode,
                    url: Some(format!("vmux://page/{step}")),
                });
                ctx.record(
                    step,
                    format!("open_pane({direction:?}, {target:?}, {mode:?})"),
                );
            }
            2 => {
                harness.app.world_mut().write_message(CloseRequest);
                ctx.record(step, "close_pane".into());
            }
            3 => {
                let req = match rng.next_usize(3) {
                    0 => FocusRequest {
                        direction: None,
                        last: false,
                    },
                    1 => FocusRequest {
                        direction: Some(directions[rng.next_usize(directions.len())]),
                        last: false,
                    },
                    _ => FocusRequest {
                        direction: None,
                        last: true,
                    },
                };
                harness.app.world_mut().write_message(req);
                ctx.record(step, format!("focus_pane({req:?})"));
            }
            4 => {
                let arrangement = arrangements[rng.next_usize(arrangements.len())];
                harness
                    .app
                    .world_mut()
                    .write_message(ArrangeRequest(arrangement));
                ctx.record(step, format!("arrange({arrangement:?})"));
            }
            5 => {
                let req = if rng.next_bool() {
                    ResizeRequest { direction: None }
                } else {
                    ResizeRequest {
                        direction: Some(directions[rng.next_usize(directions.len())]),
                    }
                };
                harness.app.world_mut().write_message(req);
                ctx.record(step, format!("resize_pane({req:?})"));
            }
            6 => {
                harness.app.world_mut().write_message(ToggleZoomRequest);
                ctx.record(step, "toggle_zoom".into());
            }
            7 => {
                harness.app.world_mut().write_message(BreakPaneRequest);
                ctx.record(step, "break_pane".into());
            }
            8 => {
                let dir = if rng.next_bool() {
                    Some("row".to_string())
                } else {
                    Some("column".to_string())
                };
                if rng.next_bool() {
                    harness.app.world_mut().write_message(JoinPaneRequest {
                        target_tab: None,
                        direction: dir.clone(),
                    });
                    ctx.record(step, format!("join_pane({dir:?})"));
                } else {
                    harness.app.world_mut().write_message(MovePaneRequest {
                        target_tab: None,
                        direction: dir.clone(),
                    });
                    ctx.record(step, format!("move_pane({dir:?})"));
                }
            }
            9 => {
                if rng.next_bool() {
                    let preset = presets[rng.next_usize(presets.len())];
                    harness
                        .app
                        .world_mut()
                        .write_message(ApplyLayoutPresetRequest { preset });
                    ctx.record(step, format!("apply_preset({preset:?})"));
                } else {
                    harness
                        .app
                        .world_mut()
                        .write_message(NextLayoutPresetRequest);
                    ctx.record(step, "next_preset".into());
                }
            }
            10 => {
                harness.app.world_mut().write_message(DisplayPanesRequest);
                ctx.record(step, "display_panes".into());
            }
            _ => {
                harness
                    .app
                    .world_mut()
                    .write_message(ToggleSynchronizePanesRequest);
                ctx.record(step, "toggle_sync_panes".into());
            }
        }
        if step % 5 == 0 {
            harness.advance(Duration::from_millis(60));
        } else {
            harness.update();
        }
        assert_host_invariants(harness.app.world_mut(), space, &ctx);
    }

    let descendants = collect_subtree(harness.app.world(), space);
    harness.app.world_mut().despawn(space);
    harness.update();
    ctx.record(99, format!("despawn_space({space:?})"));
    for entity in descendants {
        ctx.check(
            harness.app.world().get_entity(entity).is_err(),
            format!("zombie host entity {entity:?} survived Space despawn"),
        );
    }
}

#[test]
fn host_pane_plugin_state_machine_invariants_across_randomized_traces() {
    for seed in 40_001_u64..=40_300 {
        run_host_trace(seed, 35);
    }
}

#[test]
fn host_zoom_transition_clears_stale_hidden_entities_regression_seed_40006() {
    run_host_trace(40_006, 35);
}
