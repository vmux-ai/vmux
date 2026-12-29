use crate::settings::TerminalSettings;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_time::Real;
use bevy_time::prelude::*;
use vmux_contract::ComputeFocusSet;
use vmux_contract::layout::stack::ActiveTabParam;
use vmux_contract::layout::tab::TabHierarchy;
use vmux_contract::notify::{BellReceived, TerminalAlertUnseen};
use vmux_transport::ServiceMessageSet;

use super::input_queue::TerminalProcessIndex;
use super::service::TerminalViewportUpdate;
use crate::LiveTerminal;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum MonitorPhase {
    Activity,
    Bell,
    Silence,
    ClearAlerts,
}

pub(crate) struct TerminalMonitorPlugin;

impl Plugin for TerminalMonitorPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (
                MonitorPhase::Activity,
                MonitorPhase::Bell,
                MonitorPhase::Silence,
                MonitorPhase::ClearAlerts,
            )
                .chain()
                .after(ServiceMessageSet)
                .after(ComputeFocusSet),
        )
        .add_systems(Update, track_activity.in_set(MonitorPhase::Activity))
        .add_systems(Update, track_bell.in_set(MonitorPhase::Bell))
        .add_systems(Update, check_silence.in_set(MonitorPhase::Silence))
        .add_systems(
            Update,
            clear_alerts_on_focus.in_set(MonitorPhase::ClearAlerts),
        );
    }
}

#[derive(Component, Clone, Copy, Debug)]
struct TerminalActivityState {
    last_output_secs: f64,
    silence_triggered: bool,
}

fn track_activity(
    mut viewport_updates: PopulatedMessageReader<TerminalViewportUpdate>,
    monitor_config: Query<
        (Option<&TerminalProcessIndex>, Option<&TerminalSettings>),
        Or<(With<TerminalProcessIndex>, With<TerminalSettings>)>,
    >,
    active_tab: ActiveTabParam,
    tabs: TabHierarchy,
    real_time: Option<Res<Time<Real>>>,
    virtual_time: Option<Res<Time>>,
    mut states: Query<
        (
            Option<&mut TerminalActivityState>,
            Option<&mut TerminalAlertUnseen>,
        ),
        LiveTerminal,
    >,
    mut commands: Commands,
) {
    let Some(process_index) = monitor_config.iter().find_map(|(index, _)| index) else {
        return;
    };
    let now = real_time
        .as_deref()
        .map(Time::elapsed_secs_f64)
        .or_else(|| virtual_time.as_deref().map(Time::elapsed_secs_f64))
        .unwrap_or(0.0);
    let monitor_activity = monitor_config
        .iter()
        .find_map(|(_, settings)| settings)
        .is_some_and(|t| t.monitor_activity);
    let current_tab = active_tab.get();

    for update in viewport_updates.read() {
        if update.patch.changed_lines.is_empty() {
            continue;
        }
        let Some(entity) = process_index.by_process.get(&update.process_id).copied() else {
            continue;
        };
        let Ok((activity_state, existing_alert)) = states.get_mut(entity) else {
            continue;
        };
        match activity_state {
            Some(mut state) => {
                state.last_output_secs = now;
                state.silence_triggered = false;
            }
            None => {
                commands.entity(entity).insert(TerminalActivityState {
                    last_output_secs: now,
                    silence_triggered: false,
                });
            }
        }
        if monitor_activity
            && tabs
                .entity(entity)
                .is_some_and(|tab| Some(tab) != current_tab)
        {
            match existing_alert {
                Some(mut alert) => alert.activity = true,
                None => {
                    commands.entity(entity).insert(TerminalAlertUnseen {
                        activity: true,
                        ..Default::default()
                    });
                }
            }
        }
    }
}

fn track_bell(
    mut bells: PopulatedMessageReader<BellReceived>,
    process_index: Single<&TerminalProcessIndex>,
    active_tab: ActiveTabParam,
    tabs: TabHierarchy,
    mut states: Query<Option<&mut TerminalAlertUnseen>, LiveTerminal>,
    mut commands: Commands,
) {
    let current_tab = active_tab.get();
    for bell in bells.read() {
        let Some(entity) = process_index.by_process.get(&bell.process_id).copied() else {
            continue;
        };
        let Ok(existing_alert) = states.get_mut(entity) else {
            continue;
        };
        if tabs
            .entity(entity)
            .is_some_and(|tab| Some(tab) != current_tab)
        {
            match existing_alert {
                Some(mut alert) => alert.bell = true,
                None => {
                    commands.entity(entity).insert(TerminalAlertUnseen {
                        bell: true,
                        ..Default::default()
                    });
                }
            }
        }
    }
}

fn check_silence(
    settings: Query<&TerminalSettings>,
    active_tab: ActiveTabParam,
    tabs: TabHierarchy,
    real_time: Option<Res<Time<Real>>>,
    virtual_time: Option<Res<Time>>,
    mut terminals: Query<
        (
            Entity,
            &mut TerminalActivityState,
            Option<&mut TerminalAlertUnseen>,
        ),
        LiveTerminal,
    >,
    mut commands: Commands,
) {
    let silence_secs = settings.iter().next().map_or(0, |t| t.monitor_silence_secs);
    if silence_secs == 0 {
        return;
    }
    let now = real_time
        .as_deref()
        .map(Time::elapsed_secs_f64)
        .or_else(|| virtual_time.as_deref().map(Time::elapsed_secs_f64))
        .unwrap_or(0.0);
    let current_tab = active_tab.get();
    for (entity, mut state, alert) in &mut terminals {
        if state.silence_triggered || now - state.last_output_secs < silence_secs as f64 {
            continue;
        }
        state.silence_triggered = true;
        if tabs
            .entity(entity)
            .is_some_and(|tab| Some(tab) != current_tab)
        {
            match alert {
                Some(mut alert) => alert.silence = true,
                None => {
                    commands.entity(entity).insert(TerminalAlertUnseen {
                        silence: true,
                        ..Default::default()
                    });
                }
            }
        }
    }
}

fn clear_alerts_on_focus(
    active_tab: ActiveTabParam,
    tabs: TabHierarchy,
    alerted: Query<Entity, With<TerminalAlertUnseen>>,
    mut commands: Commands,
) {
    let Some(current_tab) = active_tab.get() else {
        return;
    };
    for entity in &alerted {
        if tabs.entity(entity) == Some(current_tab) {
            commands.entity(entity).remove::<TerminalAlertUnseen>();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use crate::Terminal;

    use vmux_api::protocol::ProcessId;
    use vmux_api::terminal::{TermCursor, TermLine, TermSpan};
    use vmux_contract::event::TermViewportPatch;
    use vmux_contract::layout::pane::Pane;
    use vmux_contract::layout::stack::Stack;
    use vmux_contract::layout::tab::Tab;
    use vmux_ecs::LastActivatedAt;

    use super::*;
    use crate::host::input_queue::InputQueuePlugin;

    #[test]
    fn activity_bell_and_silence_mark_background_tab_and_clear_on_focus() {
        let mut app = App::new();
        let settings = TerminalSettings {
            monitor_activity: true,
            monitor_silence_secs: 5,
            ..Default::default()
        };
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            InputQueuePlugin,
            TerminalMonitorPlugin,
        ))
        .add_message::<TerminalViewportUpdate>()
        .add_message::<BellReceived>();
        app.world_mut().spawn(settings);

        let space = app.world_mut().spawn_empty().id();
        let tab_active = app
            .world_mut()
            .spawn((Tab::default(), LastActivatedAt(10), ChildOf(space)))
            .id();
        let tab_bg = app
            .world_mut()
            .spawn((Tab::default(), LastActivatedAt(1), ChildOf(space)))
            .id();
        let pane_bg = app.world_mut().spawn((Pane, ChildOf(tab_bg))).id();
        let stack_bg = app
            .world_mut()
            .spawn((Stack::default(), ChildOf(pane_bg)))
            .id();
        let pid = ProcessId::default();
        let term = app
            .world_mut()
            .spawn((Terminal, pid, ChildOf(stack_bg)))
            .id();
        app.update();

        app.world_mut().write_message(TerminalViewportUpdate {
            process_id: pid,
            patch: TermViewportPatch {
                changed_lines: vec![(
                    0,
                    TermLine {
                        spans: vec![TermSpan {
                            text: "output".into(),
                            ..Default::default()
                        }],
                        links: Vec::new(),
                    },
                )],
                cursor: TermCursor::default(),
                cols: 80,
                rows: 24,
                selection: None,
                copy_mode: false,
                full: false,
                first_row: 0,
                total_rows: 24,
                alt: false,
                mouse: false,
                evicted_total: 0,
            },
            request_snapshot_if_hidden: false,
        });
        app.world_mut()
            .write_message(BellReceived { process_id: pid });
        app.update();

        let alert = app.world().get::<TerminalAlertUnseen>(term).unwrap();
        assert!(alert.activity);
        assert!(alert.bell);
        assert!(!alert.silence);

        app.world_mut()
            .resource_mut::<Time<Real>>()
            .advance_by(Duration::from_secs(6));
        app.update();
        let alert = app.world().get::<TerminalAlertUnseen>(term).unwrap();
        assert!(alert.silence);

        app.world_mut()
            .entity_mut(tab_bg)
            .insert(LastActivatedAt(20));
        app.world_mut()
            .entity_mut(tab_active)
            .insert(LastActivatedAt(1));
        app.update();
        assert!(app.world().get::<TerminalAlertUnseen>(term).is_none());
    }
}
