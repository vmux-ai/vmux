use std::fmt;
use std::str::FromStr;
use std::thread;
use std::time::Duration;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::message::{Message, MessageReader};
use bevy_ecs::prelude::{Component, IntoScheduleConfigs, Res, ResMut, Resource};
use vmux_test::{
    App as TestApp, MessageRecorder, MessageRecorderPlugin, PerfBudget, PerfBudgetKind,
    PerfBudgetPlugin, PerfSample, PerfSampleHistory, PerfViolation, REPLAY_SCRIPT_VERSION,
    ReplayCompleted, ReplayScript, ReplayScriptError, ReplayScriptRon, ReplayTracePlugin,
    TraceClock, TracePlayer, TraceRecorder, TraceStep,
};
use vmux_time::{Clock, ClockAdvanced};

#[derive(Message, Clone, Debug, PartialEq, Eq)]
enum CounterCommand {
    Add(i32),
    Multiply(i32),
    Label(String),
}

impl fmt::Display for CounterCommand {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Add(delta) => write!(formatter, "add:{delta}"),
            Self::Multiply(factor) => write!(formatter, "mul:{factor}"),
            Self::Label(text) => write!(formatter, "label:{text}"),
        }
    }
}

impl FromStr for CounterCommand {
    type Err = String;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        if let Some(value) = raw.strip_prefix("add:") {
            let delta = value
                .parse::<i32>()
                .map_err(|error| format!("invalid add delta {value:?}: {error}"))?;
            return Ok(Self::Add(delta));
        }
        if let Some(value) = raw.strip_prefix("mul:") {
            let factor = value
                .parse::<i32>()
                .map_err(|error| format!("invalid mul factor {value:?}: {error}"))?;
            return Ok(Self::Multiply(factor));
        }
        if let Some(text) = raw.strip_prefix("label:") {
            return Ok(Self::Label(text.to_string()));
        }
        Err(format!("unknown counter command {raw:?}"))
    }
}

#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
struct CounterLedger {
    total: i32,
    ticks: u64,
    label: String,
    history: Vec<(u64, i32)>,
}

struct CounterLedgerPlugin;

impl Plugin for CounterLedgerPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<CounterLedger>()
            .add_message::<CounterCommand>()
            .add_systems(
                Update,
                (apply_counter_commands, record_tick_snapshot).chain(),
            );
    }
}

fn apply_counter_commands(
    mut reader: MessageReader<CounterCommand>,
    mut ledger: ResMut<CounterLedger>,
) {
    for command in reader.read() {
        match command {
            CounterCommand::Add(delta) => ledger.total += *delta,
            CounterCommand::Multiply(factor) => ledger.total *= *factor,
            CounterCommand::Label(text) => ledger.label = text.clone(),
        }
    }
}

fn record_tick_snapshot(mut ledger: ResMut<CounterLedger>) {
    let tick = ledger.ticks;
    let total = ledger.total;
    ledger.history.push((tick, total));
    ledger.ticks += 1;
}

#[derive(Resource, Default)]
struct SimulatedTickDuration(Duration);

fn advance_simulated_tick_duration(clock: Option<Res<Clock>>, delay: Res<SimulatedTickDuration>) {
    if delay.0.is_zero() {
        return;
    }
    match clock {
        Some(clock) if bool::from(&*clock) => {
            let _ = ClockAdvanced::from((&*clock, delay.0));
        }
        _ => thread::sleep(delay.0),
    }
}

#[derive(Component)]
struct ArchetypeA;

#[derive(Component)]
struct ArchetypeB;

#[derive(Component)]
struct ArchetypeC;

#[derive(Component)]
struct ArchetypeD;

#[derive(Message, Clone, Debug, PartialEq, Eq)]
struct SecondarySignal(u32);

#[test]
fn replay_trace_records_roundtrips_ron_and_replays_identical_ecs_state() {
    let mut recording = TestApp::new(1_000)
        .with_plugin(CounterLedgerPlugin)
        .with_plugin(ReplayTracePlugin::<CounterCommand>::default())
        .with_plugin(ReplayTracePlugin::<CounterCommand>::default());

    let recorder_entity = recording
        .world_mut()
        .spawn(TraceRecorder::<CounterCommand>::default())
        .id();

    recording.send(CounterCommand::Add(5));
    recording.update();
    recording
        .world_mut()
        .write_message(CounterCommand::Multiply(3));
    recording.world_mut().write_message(CounterCommand::Add(2));
    recording.update();
    recording.send(CounterCommand::Label(
        "line 1\n\"quoted\" \\ done".to_string(),
    ));

    let expected_ledger = recording.assert_resource::<CounterLedger>().clone();
    assert_eq!(expected_ledger.total, 17);
    assert_eq!(expected_ledger.label, "line 1\n\"quoted\" \\ done");
    assert_eq!(
        expected_ledger.history,
        vec![(0, 5), (1, 5), (2, 17), (3, 17)]
    );

    let recorded = recording
        .world()
        .get::<TraceRecorder<CounterCommand>>(recorder_entity)
        .expect("recorder component");
    assert_eq!(
        recorded.steps,
        vec![
            TraceStep {
                tick: 0,
                payload: CounterCommand::Add(5),
            },
            TraceStep {
                tick: 2,
                payload: CounterCommand::Multiply(3),
            },
            TraceStep {
                tick: 2,
                payload: CounterCommand::Add(2),
            },
            TraceStep {
                tick: 3,
                payload: CounterCommand::Label("line 1\n\"quoted\" \\ done".to_string()),
            },
        ]
    );

    let script = ReplayScript::from(recorded);
    assert_eq!(script.version, REPLAY_SCRIPT_VERSION);
    let encoded = ReplayScriptRon::try_from(&script).expect("encode replay RON");
    assert!(encoded.0.contains("version: 1,"));
    assert!(encoded.0.contains("tick: 2,"));

    let decoded =
        ReplayScript::<CounterCommand>::try_from(encoded.0.as_str()).expect("decode replay RON");
    assert_eq!(decoded, script);
    let decoded_from_ron =
        ReplayScript::<CounterCommand>::try_from(&encoded).expect("decode from wrapper");
    assert_eq!(decoded_from_ron, script);

    let mut replaying = TestApp::new(1_000)
        .with_plugin(CounterLedgerPlugin)
        .with_plugin(ReplayTracePlugin::<CounterCommand>::default())
        .with_plugin(ReplayTracePlugin::<SecondarySignal>::default())
        .with_plugin(PerfBudgetPlugin)
        .with_plugin(MessageRecorderPlugin::<ReplayCompleted>::default());

    let player_entity = replaying.world_mut().spawn(TracePlayer::from(decoded)).id();

    replaying.update_n(4);

    let replayed_ledger = replaying.assert_resource::<CounterLedger>().clone();
    assert_eq!(replayed_ledger, expected_ledger);

    let player = replaying
        .world()
        .get::<TracePlayer<CounterCommand>>(player_entity)
        .expect("player component");
    assert!(player.completed);
    assert_eq!(player.cursor, 4);
    assert_eq!(
        replaying
            .world()
            .get::<TraceClock>(player_entity)
            .map(|clock| clock.tick),
        Some(4)
    );
    assert_eq!(
        replaying
            .assert_resource::<MessageRecorder<ReplayCompleted>>()
            .0,
        vec![ReplayCompleted {
            player: player_entity,
            replayed_steps: 4,
            final_tick: 3,
        }]
    );

    replaying.update_n(2);
    assert_eq!(
        replaying
            .assert_resource::<MessageRecorder<ReplayCompleted>>()
            .0
            .len(),
        1
    );
}

#[test]
fn replay_script_ron_handles_empty_scripts_and_rejects_invalid_inputs() {
    let empty = ReplayScript::<CounterCommand>::default();
    let encoded = ReplayScriptRon::try_from(&empty).expect("encode empty script");
    let decoded = ReplayScript::<CounterCommand>::try_from(&encoded).expect("decode empty script");
    assert_eq!(decoded, empty);

    let mut app = TestApp::new(2_000)
        .with_plugin(ReplayTracePlugin::<CounterCommand>::default())
        .with_plugin(MessageRecorderPlugin::<ReplayCompleted>::default());
    let player = app.world_mut().spawn(TracePlayer::from(decoded)).id();
    app.update();
    assert_eq!(
        app.assert_resource::<MessageRecorder<ReplayCompleted>>().0,
        vec![ReplayCompleted {
            player,
            replayed_steps: 0,
            final_tick: 0,
        }]
    );

    let bad_version_script = ReplayScript::<CounterCommand> {
        version: 2,
        steps: Vec::new(),
    };
    assert_eq!(
        ReplayScriptRon::try_from(&bad_version_script).unwrap_err(),
        ReplayScriptError::UnsupportedVersion {
            expected: 1,
            actual: 2,
        }
    );

    assert_eq!(
        ReplayScript::<CounterCommand>::try_from("(version: 9, steps: [])").unwrap_err(),
        ReplayScriptError::UnsupportedVersion {
            expected: 1,
            actual: 9,
        }
    );

    assert_eq!(
        ReplayScript::<CounterCommand>::try_from("(steps: [])").unwrap_err(),
        ReplayScriptError::MissingField {
            container: "ReplayScript",
            field: "version",
        }
    );

    assert_eq!(
        ReplayScript::<CounterCommand>::try_from("(version: 1, version: 1, steps: [])")
            .unwrap_err(),
        ReplayScriptError::DuplicateField {
            container: "ReplayScript",
            field: "version",
        }
    );

    assert!(matches!(
        ReplayScript::<CounterCommand>::try_from(
            "(version: 1, steps: [(tick: 0, payload: \"bad\")])"
        )
        .unwrap_err(),
        ReplayScriptError::InvalidPayload {
            step_index: 0,
            tick: 0,
            ..
        }
    ));

    assert!(matches!(
        ReplayScript::<CounterCommand>::try_from(
            "(version: 1, steps: [(tick: 0, payload: \"\\q\")])"
        )
        .unwrap_err(),
        ReplayScriptError::InvalidStringEscape { escape: 'q', .. }
    ));

    assert!(matches!(
        ReplayScript::<CounterCommand>::try_from("(version: 1, steps: []) trailing").unwrap_err(),
        ReplayScriptError::UnexpectedToken { .. }
    ));

    assert!(matches!(
        ReplayScript::<CounterCommand>::try_from("   ").unwrap_err(),
        ReplayScriptError::UnexpectedEof { .. }
    ));
}

#[test]
fn perf_budget_plugin_stays_silent_within_limits_and_flags_entity_archetype_and_time_violations() {
    let mut harness = TestApp::new(3_000)
        .with_plugin(PerfBudgetPlugin)
        .with_plugin(PerfBudgetPlugin)
        .with_plugin(MessageRecorderPlugin::<PerfViolation>::default());
    harness
        .init_resource::<SimulatedTickDuration>()
        .add_systems(Update, advance_simulated_tick_duration);

    let monitor = harness
        .world_mut()
        .spawn(PerfBudget {
            max_entities: Some(1_000),
            max_archetypes: Some(1_000),
            max_tick_us: Some(5_000_000),
        })
        .id();

    harness.update();

    let baseline_sample = *harness
        .world()
        .get::<PerfSample>(monitor)
        .expect("latest PerfSample");
    assert_eq!(baseline_sample.tick, 0);
    assert_eq!(
        baseline_sample.entities,
        harness.world().iter_entities().count()
    );
    assert_eq!(
        baseline_sample.archetypes,
        harness.world().archetypes().len()
    );
    assert!(
        harness
            .assert_resource::<MessageRecorder<PerfViolation>>()
            .0
            .is_empty()
    );

    harness.world_mut().entity_mut(monitor).insert(PerfBudget {
        max_entities: Some(baseline_sample.entities + 1),
        max_archetypes: Some(baseline_sample.archetypes + 1),
        max_tick_us: Some(1_000),
    });
    harness.world_mut().spawn(ArchetypeA);
    harness.world_mut().spawn(ArchetypeB);
    harness.world_mut().spawn((ArchetypeC, ArchetypeD));
    harness
        .world_mut()
        .resource_mut::<SimulatedTickDuration>()
        .0 = Duration::from_millis(8);

    harness.update();

    let next_sample = *harness
        .world()
        .get::<PerfSample>(monitor)
        .expect("updated PerfSample");
    assert_eq!(next_sample.tick, 1);
    assert_eq!(next_sample.entities, baseline_sample.entities + 3);
    assert!(next_sample.archetypes >= baseline_sample.archetypes + 3);
    assert_eq!(next_sample.tick_us, 8_000);

    let history = harness
        .world()
        .get::<PerfSampleHistory>(monitor)
        .expect("PerfSampleHistory");
    assert_eq!(history.samples.len(), 2);
    assert!(history.last_tick_instant.is_some());

    let violations = &harness
        .assert_resource::<MessageRecorder<PerfViolation>>()
        .0;
    assert_eq!(violations.len(), 3);
    assert!(violations.iter().any(|violation| {
        violation.monitor == monitor
            && violation.tick == 1
            && violation.kind == PerfBudgetKind::Entities
            && violation.actual == (baseline_sample.entities + 3) as u64
            && violation.limit == (baseline_sample.entities + 1) as u64
    }));
    assert!(violations.iter().any(|violation| {
        violation.monitor == monitor
            && violation.tick == 1
            && violation.kind == PerfBudgetKind::Archetypes
            && violation.actual > violation.limit
    }));
    assert!(violations.iter().any(|violation| {
        violation.monitor == monitor
            && violation.tick == 1
            && violation.kind == PerfBudgetKind::TickDurationUs
            && violation.actual == 8_000
            && violation.limit == 1_000
    }));

    let mut real_app = App::new();
    real_app
        .add_plugins((
            PerfBudgetPlugin,
            MessageRecorderPlugin::<PerfViolation>::default(),
        ))
        .insert_resource(SimulatedTickDuration(Duration::from_millis(5)))
        .add_systems(Update, advance_simulated_tick_duration);
    let real_monitor = real_app
        .world_mut()
        .spawn(PerfBudget {
            max_entities: None,
            max_archetypes: None,
            max_tick_us: Some(1_000),
        })
        .id();
    real_app.update();
    let real_violations = &real_app
        .world()
        .resource::<MessageRecorder<PerfViolation>>()
        .0;
    assert_eq!(real_violations.len(), 1);
    assert_eq!(real_violations[0].monitor, real_monitor);
    assert_eq!(real_violations[0].kind, PerfBudgetKind::TickDurationUs);
    assert!(real_violations[0].actual > 1_000);
}
