use std::time::Duration;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::input::KeyStroke;
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin, Instant};
use vmux_ecs::{DomainSet, JobWake, PipelinePlugin};
use vmux_manifest::command::{KeymapView, ScopedCommand};
use vmux_manifest::manifest::ManifestPlugin;

use super::command_bar::CommandBarPlugin;
use crate::host::snapshot::UiStatePlugin;
use crate::{
    CommandInvocation, CommandRuntimePlugin, DispatchCommandInvocations, KeyCombo, KeyContext,
    Keymap,
};

#[derive(Default)]
pub struct CommandPlugin {
    pub command_bar: bool,
}

impl Plugin for CommandPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            ManifestPlugin::new(crate::Feature::MANIFEST),
            CommandRuntimePlugin,
            PipelinePlugin,
            DeadlinePlugin::<CommandSettleWake>::default(),
            UiStatePlugin,
        ))
        .add_observer(resolve)
        .add_systems(
            Update,
            log.after(DomainSet::Command)
                .before(DispatchCommandInvocations),
        )
        .add_systems(Last, wake.run_if(wake_needed));
        if self.command_bar {
            app.add_plugins(CommandBarPlugin);
        }
        let world = app.world_mut();
        if world.query::<&Settle>().iter(world).next().is_none() {
            world.spawn((Name::new("Command settle"), Settle::default()));
        }
    }
}

fn resolve(
    trigger: On<vmux_ecs::UiEvent<KeyStroke>>,
    If(keymap): If<Single<&Keymap>>,
    contexts: Query<&KeyContext>,
    mut invocations: MessageWriter<CommandInvocation>,
) {
    let page = trigger.event_target();
    let (Ok(context), Some(pressed)) = (
        contexts.get(page),
        KeyCombo::try_from(&trigger.payload).ok(),
    ) else {
        return;
    };
    let view = KeymapView::from((*keymap, context));
    let Some(command) = ScopedCommand::from((&view, &pressed)).0 else {
        return;
    };
    invocations.write(CommandInvocation::from((page, command)));
}

const COMMAND_SETTLE_WINDOW: Duration = Duration::from_millis(150);
const SETTLE_FRAME_INTERVAL: Duration = Duration::from_millis(16);

struct CommandSettleWake;

#[derive(Component, Default)]
struct Settle {
    until: Option<Instant>,
}

fn wake_needed(mut reader: MessageReader<CommandInvocation>, settles: Query<&Settle>) -> bool {
    reader.read().count() > 0 || settles.single().is_ok_and(|settle| settle.until.is_some())
}

fn wake(
    If(settle): If<Single<(Entity, &mut Settle, Has<Deadline<CommandSettleWake>>)>>,
    mut reader: MessageReader<CommandInvocation>,
    wake: Option<Res<JobWake>>,
    clock: Res<Clock>,
    mut commands: Commands,
) {
    let (entity, mut settle, has_deadline) = settle.into_inner();
    let now = Instant::from(&*clock);
    if reader.read().count() > 0 {
        settle.until = Some(now + COMMAND_SETTLE_WINDOW);
    }
    let Some(until) = settle.until else {
        return;
    };
    if now >= until || wake.is_none() {
        settle.until = None;
        if has_deadline {
            commands
                .entity(entity)
                .remove::<Deadline<CommandSettleWake>>();
        }
        return;
    }
    if has_deadline {
        return;
    }
    let deadline = (now + SETTLE_FRAME_INTERVAL).min(until);
    commands
        .entity(entity)
        .insert(Deadline::<CommandSettleWake>::from(deadline));
}

fn log(mut reader: PopulatedMessageReader<CommandInvocation>, names: Query<&Name>) {
    for invocation in reader.read() {
        let who = names
            .get(invocation.caller)
            .map(Name::as_str)
            .unwrap_or("unknown");
        tracing::info!(
            target: "vmux_command::invocation",
            caller = %who,
            id = %invocation.id,
            "CommandInvocation"
        );
    }
}

#[cfg(test)]
mod tests {
    use std::thread;
    use std::time::{Duration, Instant};

    use bevy_ecs::message::Messages;
    use bevy_input::keyboard::KeyCode;
    use vmux_api::input::KeyModifiers;
    use vmux_test::{Driver, JobWake as TestJobWake};

    use super::*;
    use crate::{Binding, Modifiers, Shortcut, Source, When};

    #[test]
    fn command_settlement_wakes_on_paced_timers_and_then_becomes_idle() {
        let mut app = Seam::app();
        let (wake, wakes) = TestJobWake::channel(64);
        app.insert_resource(wake);
        app.world_mut().write_message(CommandInvocation::from((
            Entity::PLACEHOLDER,
            "settle-test",
        )));
        app.update();
        wakes
            .recv_timeout(Duration::from_secs(1))
            .expect("settlement timer never woke");
        assert!(wakes.try_recv().is_err());
        app.update();

        let deadline = Instant::now() + Duration::from_secs(1);
        let mut total_wakes = 1usize;
        while app
            .world_mut()
            .query::<&Settle>()
            .single(app.world())
            .expect("command settle")
            .until
            .is_some()
        {
            let remaining = deadline
                .checked_duration_since(Instant::now())
                .expect("settlement did not finish");
            wakes
                .recv_timeout(remaining)
                .expect("settlement completion lost its wake");
            total_wakes += 1 + wakes.try_iter().count();
            app.update();
        }
        thread::sleep(Duration::from_millis(20));
        total_wakes += wakes.try_iter().count();
        assert!(
            total_wakes < 20,
            "settlement requested {total_wakes} unpaced updates"
        );
        Driver(&mut app).update_n(10);
        thread::sleep(Duration::from_millis(20));
        assert!(wakes.try_recv().is_err());
    }

    struct Seam;

    impl Seam {
        fn app() -> App {
            let ctrl = Modifiers {
                ctrl: true,
                shift: false,
                alt: false,
                super_key: false,
            };
            let mut keymap = Keymap::default();
            keymap.extend([
                (
                    Source::Settings,
                    Binding {
                        shortcut: Shortcut::Direct(KeyCombo {
                            key: KeyCode::KeyN,
                            modifiers: ctrl,
                        }),
                        command: "command_bar_next".to_string(),
                        when: When::try_from("command-bar").ok(),
                        repeatable: false,
                    },
                ),
                (
                    Source::Settings,
                    Binding {
                        shortcut: Shortcut::Direct(KeyCombo {
                            key: KeyCode::KeyX,
                            modifiers: ctrl,
                        }),
                        command: "stack_close".to_string(),
                        when: None,
                        repeatable: false,
                    },
                ),
            ]);
            keymap
                .registered
                .extend(["command_bar_next".to_string(), "stack_close".to_string()]);

            let mut app = App::new();
            app.add_plugins((
                bevy_app::TaskPoolPlugin::default(),
                vmux_ecs::UiIpcPlugin,
                vmux_manifest::RegistryPlugin,
                CommandPlugin::default(),
            ));
            app.update();
            let mut query = app.world_mut().query::<&mut Keymap>();
            *query.single_mut(app.world_mut()).expect("command keymap") = keymap;
            app
        }

        fn page(app: &mut App, context: &[&str]) -> Entity {
            let context: KeyContext = context.iter().map(|key| (*key).to_string()).collect();
            app.world_mut().spawn(context).id()
        }

        fn press(app: &mut App, page: Entity, code: &str) -> Vec<(Entity, String)> {
            let ctrl = Modifiers {
                ctrl: true,
                shift: false,
                alt: false,
                super_key: false,
            };
            app.world_mut().trigger(vmux_ecs::UiEvent {
                page,
                payload: KeyStroke {
                    key: code.to_string(),
                    code: code.to_string(),
                    mods: KeyModifiers::from(ctrl),
                    text: None,
                    repeat: false,
                },
            });
            app.update();
            app.world_mut()
                .resource_mut::<Messages<CommandInvocation>>()
                .drain()
                .map(|invocation| (invocation.caller, invocation.id))
                .collect()
        }
    }

    #[test]
    fn a_scoped_binding_resolves_only_on_the_surface_that_published_it() {
        let mut app = Seam::app();
        let bar = Seam::page(&mut app, &["command-bar"]);
        let plain = Seam::page(&mut app, &["terminal"]);

        assert_eq!(
            Seam::press(&mut app, bar, "KeyN"),
            vec![(bar, "command_bar_next".to_string())]
        );
        assert_eq!(Seam::press(&mut app, plain, "KeyN"), vec![]);
    }

    #[test]
    fn an_unconditional_binding_is_not_answered_a_second_time() {
        let mut app = Seam::app();
        let bar = Seam::page(&mut app, &["command-bar"]);

        assert_eq!(Seam::press(&mut app, bar, "KeyX"), vec![]);
    }

    #[derive(Resource, Default)]
    struct Answered(Vec<bool>);

    impl Answered {
        fn record(
            trigger: On<vmux_ecs::UiEvent<KeyStroke>>,
            keymap: Single<&Keymap>,
            contexts: Query<&KeyContext>,
            mut answered: ResMut<Self>,
        ) {
            let is_answered = contexts
                .get(trigger.event_target())
                .ok()
                .zip(KeyCombo::try_from(&trigger.payload).ok())
                .and_then(|(context, key)| {
                    let view = KeymapView::from((*keymap, context));
                    ScopedCommand::from((&view, &key)).0
                })
                .is_some();
            answered.0.push(is_answered);
        }
    }

    #[test]
    fn only_a_scoped_binding_takes_a_key_from_the_surfaces_own_keymap() {
        let mut app = Seam::app();
        app.init_resource::<Answered>()
            .add_observer(Answered::record);
        let bar = Seam::page(&mut app, &["command-bar"]);
        let plain = Seam::page(&mut app, &["terminal"]);

        Seam::press(&mut app, bar, "KeyN");
        Seam::press(&mut app, plain, "KeyN");
        Seam::press(&mut app, bar, "KeyX");

        assert_eq!(
            app.world().resource::<Answered>().0,
            vec![true, false, false]
        );
    }
}
