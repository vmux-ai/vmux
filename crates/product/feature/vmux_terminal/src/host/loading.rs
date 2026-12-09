use std::time::{Duration, Instant};

use bevy::prelude::*;
use vmux_ecs::ProcessId;
use vmux_ecs::page::PageReady;
use vmux_ecs::service::ServiceMessageSet;
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin, TimePlugin};

use crate::Terminal;
use crate::event::TermLoadingEvent;

use super::plugin::ShellOutputSeen;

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
                    arm_shell_on_restart,
                    announce_slow_shell_boot.after(ServiceMessageSet),
                    clear_shell.after(ServiceMessageSet),
                    set_shell_icon,
                ),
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
        (With<Terminal>, Without<ShellOutputSeen>),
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

fn clear_shell(
    loading: Query<
        (
            Entity,
            &ShellLoading,
            Has<ShellOutputSeen>,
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
    for (entity, state, output_seen, has_deadline) in &loading {
        let elapsed = now.saturating_duration_since(state.since);
        if !output_seen && elapsed < ShellLoading::TIMEOUT {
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
}
