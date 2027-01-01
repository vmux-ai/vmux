use std::time::{Duration, Instant};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::icon::ShellIcon;
use vmux_contract::event::TerminalUiState;
use vmux_ecs::ProcessId;
use vmux_ecs::page::PageReady;
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin};
use vmux_transport::ServiceMessageSet;

use crate::event::TermLoadingEvent;
use crate::{ProcessExited, Terminal};

use super::plugin::{ServiceSyncSet, ShellOutputSeen};

struct ShellLoadingDeadline;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum LoadingPhase {
    Arm,
    Restart,
    Clear,
    Announce,
    Icon,
}

pub(crate) struct LoadingPlugin;

impl Plugin for LoadingPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(DeadlinePlugin::<ShellLoadingDeadline>::default())
            .configure_sets(
                Update,
                (
                    LoadingPhase::Arm,
                    LoadingPhase::Restart,
                    LoadingPhase::Clear,
                    LoadingPhase::Announce,
                    LoadingPhase::Icon,
                )
                    .chain()
                    .after(ServiceMessageSet)
                    .after(ServiceSyncSet),
            )
            .add_systems(Update, arm_shell.in_set(LoadingPhase::Arm))
            .add_systems(Update, arm_shell_on_restart.in_set(LoadingPhase::Restart))
            .add_systems(Update, clear_shell.in_set(LoadingPhase::Clear))
            .add_systems(
                Update,
                announce_slow_shell_boot.in_set(LoadingPhase::Announce),
            )
            .add_systems(Update, set_shell_icon.in_set(LoadingPhase::Icon));
    }
}

#[derive(Component, Debug, Clone, Copy)]
pub(crate) struct ShellLoading {
    pub(crate) since: Instant,
    pub(crate) announced: bool,
}

impl ShellLoading {
    const TIMEOUT: Duration = Duration::from_secs(10);
    const BOOT_GRACE: Duration = Duration::from_millis(250);
}

fn set_shell_icon(
    mut terminals: Query<
        (&crate::launch::TerminalLaunch, &mut vmux_ecs::PageMetadata),
        With<Terminal>,
    >,
) {
    for (launch, mut metadata) in &mut terminals {
        if metadata.icon != vmux_api::PageIcon::None {
            continue;
        }
        if let Ok(icon) = vmux_api::BuiltinIcon::try_from(ShellIcon(&launch.command)) {
            metadata.icon = vmux_api::PageIcon::Builtin(icon);
        }
    }
}

fn arm_shell(
    newly_ready: Query<(Entity, Has<ShellOutputSeen>), (With<Terminal>, Added<PageReady>)>,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
) {
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| clock.now());
    for (entity, output_seen) in &newly_ready {
        if output_seen {
            continue;
        }
        let mut target = commands.entity(entity);
        target.insert(ShellLoading {
            since: now,
            announced: false,
        });
        if let Some(clock) = clock.as_deref() {
            target.insert(Deadline::<ShellLoadingDeadline>::from((
                clock,
                ShellLoading::BOOT_GRACE,
            )));
        }
    }
}

fn announce_slow_shell_boot(
    mut waiting: Query<
        (
            Entity,
            &mut ShellLoading,
            Has<Deadline<ShellLoadingDeadline>>,
        ),
        (
            With<Terminal>,
            Without<ShellOutputSeen>,
            Without<ProcessExited>,
        ),
    >,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
) {
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| clock.now());
    for (entity, mut loading, has_deadline) in &mut waiting {
        if loading.announced {
            continue;
        }
        let elapsed = now.saturating_duration_since(loading.since);
        if elapsed >= ShellLoading::TIMEOUT {
            continue;
        }
        if elapsed < ShellLoading::BOOT_GRACE {
            if !has_deadline && let Some(clock) = clock.as_deref() {
                commands
                    .entity(entity)
                    .insert(Deadline::<ShellLoadingDeadline>::from((
                        clock,
                        ShellLoading::BOOT_GRACE.saturating_sub(elapsed),
                    )));
            }
            continue;
        }
        loading.announced = true;
        if let Some(clock) = clock.as_deref() {
            let remaining = ShellLoading::TIMEOUT.saturating_sub(elapsed);
            commands
                .entity(entity)
                .insert(Deadline::<ShellLoadingDeadline>::from((clock, remaining)));
        }
        commands.trigger(vmux_ecs::UiStateWrite::<TerminalUiState>::from_event(
            entity,
            &TermLoadingEvent {
                loading: true,
                label: "Terminal".to_string(),
                segment: "terminal".to_string(),
            },
        ));
    }
}

fn arm_shell_on_restart(
    restarted: Query<
        Entity,
        (
            With<Terminal>,
            With<PageReady>,
            Without<ShellLoading>,
            Changed<ProcessId>,
        ),
    >,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
) {
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| clock.now());
    for entity in &restarted {
        let mut target = commands.entity(entity);
        target.insert(ShellLoading {
            since: now,
            announced: false,
        });
        if let Some(clock) = clock.as_deref() {
            target.insert(Deadline::<ShellLoadingDeadline>::from((
                clock,
                ShellLoading::BOOT_GRACE,
            )));
        }
    }
}

fn clear_shell(
    loading: Query<
        (
            Entity,
            &ShellLoading,
            Has<ShellOutputSeen>,
            Has<ProcessExited>,
            Has<Deadline<ShellLoadingDeadline>>,
        ),
        With<Terminal>,
    >,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
) {
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| clock.now());
    for (entity, state, output_seen, exited, has_deadline) in &loading {
        let elapsed = now.saturating_duration_since(state.since);
        if !output_seen && !exited && elapsed < ShellLoading::TIMEOUT {
            if !has_deadline
                && state.announced
                && let Some(clock) = clock.as_deref()
            {
                commands
                    .entity(entity)
                    .insert(Deadline::<ShellLoadingDeadline>::from((
                        clock,
                        ShellLoading::TIMEOUT.saturating_sub(elapsed),
                    )));
            }
            continue;
        }
        commands
            .entity(entity)
            .remove::<(ShellLoading, Deadline<ShellLoadingDeadline>)>();
        if !state.announced {
            continue;
        }
        commands.trigger(vmux_ecs::UiStateWrite::<TerminalUiState>::from_event(
            entity,
            &TermLoadingEvent {
                loading: false,
                label: "Terminal".to_string(),
                segment: "terminal".to_string(),
            },
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use vmux_test::{App as TestApp, RecordedUiState};

    #[test]
    fn arm_shell_schedules_and_clears_loading_deadline() {
        let mut app = TestApp::new(1_000).with_plugin(LoadingPlugin);

        let terminal = app.app.world_mut().spawn((Terminal, PageReady)).id();
        app.update();
        assert!(app.app.world().get::<ShellLoading>(terminal).is_some());
        assert!(
            app.app
                .world()
                .get::<Deadline<ShellLoadingDeadline>>(terminal)
                .is_some()
        );

        app.app
            .world_mut()
            .entity_mut(terminal)
            .insert(ShellOutputSeen);
        app.update();
        assert!(app.app.world().get::<ShellLoading>(terminal).is_none());
        assert!(
            app.app
                .world()
                .get::<Deadline<ShellLoadingDeadline>>(terminal)
                .is_none()
        );
    }

    #[test]
    fn clear_shell_runs_before_announce_on_timeout_jump_and_clears_on_process_exit() {
        let mut app = TestApp::new(1_000)
            .with_plugin(LoadingPlugin)
            .record_ui_state::<TerminalUiState>();

        let jumped = app.app.world_mut().spawn((Terminal, PageReady)).id();
        app.update();
        app.advance(Duration::from_secs(15));
        assert!(app.app.world().get::<ShellLoading>(jumped).is_none());
        assert!(
            app.app
                .world()
                .iter_entities()
                .find_map(|entity| entity.get::<RecordedUiState<TerminalUiState>>())
                .expect("recorded terminal state")
                .writes
                .iter()
                .all(|(_, update)| update.loading.is_none())
        );

        let exited = app.app.world_mut().spawn((Terminal, PageReady)).id();
        app.update();
        app.advance(Duration::from_millis(300));
        app.app.world_mut().entity_mut(exited).insert(ProcessExited);
        app.update();
        assert!(app.app.world().get::<ShellLoading>(exited).is_none());
        assert!(
            app.app
                .world()
                .get::<Deadline<ShellLoadingDeadline>>(exited)
                .is_none()
        );
        let events: Vec<bool> = app
            .app
            .world()
            .iter_entities()
            .find_map(|entity| entity.get::<RecordedUiState<TerminalUiState>>())
            .expect("recorded terminal state")
            .writes
            .iter()
            .filter_map(|(_, update)| update.loading.as_ref().map(|event| event.loading))
            .collect();
        assert_eq!(events, vec![true, false]);
    }
}
