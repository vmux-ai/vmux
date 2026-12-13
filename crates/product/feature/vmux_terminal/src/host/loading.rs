use std::time::{Duration, Instant};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::ProcessId;
use vmux_ecs::page::PageReady;
use vmux_ecs::service::ServiceMessageSet;
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin, TimePlugin};

use crate::event::TermLoadingEvent;
use crate::{ProcessExited, Terminal};

use super::plugin::{ServiceSyncSet, ShellOutputSeen};

struct ShellLoadingDeadline;

pub(crate) struct LoadingPlugin;

impl Plugin for LoadingPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<TimePlugin>() {
            app.add_plugins(TimePlugin);
        }
        app.add_plugins(DeadlinePlugin::<ShellLoadingDeadline>::default())
            .add_systems(
                Update,
                (
                    arm_shell,
                    ApplyDeferred,
                    arm_shell_on_restart,
                    ApplyDeferred,
                    clear_shell,
                    ApplyDeferred,
                    announce_slow_shell_boot,
                    set_shell_icon,
                )
                    .chain()
                    .after(ServiceMessageSet)
                    .after(ServiceSyncSet),
            );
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
        if !metadata.icon.is_none() {
            continue;
        }
        if let Some(icon) = vmux_api::BuiltinIcon::for_shell(&launch.command) {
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
        .map_or_else(Instant::now, |clock| vmux_ecs::time::ClockOps(clock).now());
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
            target.insert(Deadline::<ShellLoadingDeadline>::after(
                clock,
                ShellLoading::BOOT_GRACE,
            ));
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
        .map_or_else(Instant::now, |clock| vmux_ecs::time::ClockOps(clock).now());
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
                    .insert(Deadline::<ShellLoadingDeadline>::after(
                        clock,
                        ShellLoading::BOOT_GRACE.saturating_sub(elapsed),
                    ));
            }
            continue;
        }
        loading.announced = true;
        if let Some(clock) = clock.as_deref() {
            let remaining = ShellLoading::TIMEOUT.saturating_sub(elapsed);
            commands
                .entity(entity)
                .insert(Deadline::<ShellLoadingDeadline>::after(clock, remaining));
        }
        commands.trigger(
            vmux_ecs::UiStateWrite::<vmux_ecs::event::TerminalUiState>::from_event(
                entity,
                &TermLoadingEvent {
                    loading: true,
                    label: "Terminal".to_string(),
                    segment: "terminal".to_string(),
                },
            ),
        );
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
        .map_or_else(Instant::now, |clock| vmux_ecs::time::ClockOps(clock).now());
    for entity in &restarted {
        let mut target = commands.entity(entity);
        target.insert(ShellLoading {
            since: now,
            announced: false,
        });
        if let Some(clock) = clock.as_deref() {
            target.insert(Deadline::<ShellLoadingDeadline>::after(
                clock,
                ShellLoading::BOOT_GRACE,
            ));
        }
    }
}

#[allow(clippy::type_complexity)]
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
        .map_or_else(Instant::now, |clock| vmux_ecs::time::ClockOps(clock).now());
    for (entity, state, output_seen, exited, has_deadline) in &loading {
        let elapsed = now.saturating_duration_since(state.since);
        if !output_seen && !exited && elapsed < ShellLoading::TIMEOUT {
            if !has_deadline
                && state.announced
                && let Some(clock) = clock.as_deref()
            {
                commands
                    .entity(entity)
                    .insert(Deadline::<ShellLoadingDeadline>::after(
                        clock,
                        ShellLoading::TIMEOUT.saturating_sub(elapsed),
                    ));
            }
            continue;
        }
        commands
            .entity(entity)
            .remove::<(ShellLoading, Deadline<ShellLoadingDeadline>)>();
        if !state.announced {
            continue;
        }
        commands.trigger(
            vmux_ecs::UiStateWrite::<vmux_ecs::event::TerminalUiState>::from_event(
                entity,
                &TermLoadingEvent {
                    loading: false,
                    label: "Terminal".to_string(),
                    segment: "terminal".to_string(),
                },
            ),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arm_shell_schedules_and_clears_loading_deadline() {
        let mut app = App::new();
        app.add_plugins(LoadingPlugin);
        let clock = Clock::fake(1_000);
        app.insert_resource(clock);

        let terminal = app.world_mut().spawn((Terminal, PageReady)).id();
        app.update();
        assert!(app.world().get::<ShellLoading>(terminal).is_some());
        assert!(
            app.world()
                .get::<Deadline<ShellLoadingDeadline>>(terminal)
                .is_some()
        );

        app.world_mut().entity_mut(terminal).insert(ShellOutputSeen);
        app.update();
        assert!(app.world().get::<ShellLoading>(terminal).is_none());
        assert!(
            app.world()
                .get::<Deadline<ShellLoadingDeadline>>(terminal)
                .is_none()
        );
    }

    #[test]
    fn clear_shell_runs_before_announce_on_timeout_jump_and_clears_on_process_exit() {
        let mut app = App::new();
        app.add_plugins(LoadingPlugin);
        let clock = Clock::fake(1_000);
        app.insert_resource(clock.clone());
        let events = std::sync::Arc::new(std::sync::Mutex::new(Vec::<bool>::new()));
        let captured = std::sync::Arc::clone(&events);
        app.add_observer(
            move |trigger: On<vmux_ecs::UiStateWrite<vmux_ecs::event::TerminalUiState>>| {
                if let Some(event) = &vmux_ecs::UiStateWriteOps(trigger.event()).update().loading {
                    captured.lock().unwrap().push(event.loading);
                }
            },
        );

        let jumped = app.world_mut().spawn((Terminal, PageReady)).id();
        app.update();
        vmux_ecs::time::ClockOps(&clock).advance(Duration::from_secs(15));
        app.update();
        assert!(app.world().get::<ShellLoading>(jumped).is_none());
        assert!(events.lock().unwrap().is_empty());

        let exited = app.world_mut().spawn((Terminal, PageReady)).id();
        app.update();
        vmux_ecs::time::ClockOps(&clock).advance(Duration::from_millis(300));
        app.update();
        app.world_mut().entity_mut(exited).insert(ProcessExited);
        app.update();
        assert!(app.world().get::<ShellLoading>(exited).is_none());
        assert!(
            app.world()
                .get::<Deadline<ShellLoadingDeadline>>(exited)
                .is_none()
        );
        assert_eq!(*events.lock().unwrap(), vec![true, false]);
    }
}
