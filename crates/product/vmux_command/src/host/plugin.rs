use std::time::Duration;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::input::KeyStroke;
use vmux_api::protocol::AgentCommandResult;
use vmux_contract::agent::{
    AgentCommandResponse, AgentRequestMessage, AgentRequestRoutePlugin, AgentRequestRouteSet,
    CommandOrigin,
};

use super::tool::AgentInvokeCommand;
use crate::host::snapshot::UiStatePlugin;
use crate::{
    CommandDefinition, CommandInvocation, CommandRuntimePlugin, DispatchCommandInvocations,
    KeyCombo, KeyContext, Keymap,
};
use vmux_contract::team::{Agent, Profile, User};
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin, Instant};
use vmux_ecs::{DomainSet, JobWake, PipelinePlugin};

#[derive(Default)]
pub struct CommandPlugin {
    pub command_bar: bool,
}

impl Plugin for CommandPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            CommandRuntimePlugin,
            PipelinePlugin,
            DeadlinePlugin::<CommandSettleWake>::default(),
            vmux_ecs::WinitWakePlugin,
        ))
        .add_plugins((
            AgentRequestRoutePlugin::<AgentInvokeCommand>::default(),
            UiStatePlugin,
            crate::CommandToolPlugin,
        ))
        .add_observer(resolve)
        .add_systems(
            Update,
            invoke
                .pipe(apply_agent_invocations)
                .after(AgentRequestRouteSet),
        )
        .add_systems(
            Update,
            log.after(DomainSet::Command)
                .before(DispatchCommandInvocations),
        )
        .add_systems(Last, wake.run_if(wake_needed));
        if self.command_bar {
            app.add_plugins(crate::CommandBarPlugin);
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
    let (Ok(context), Some(pressed)) =
        (contexts.get(page), KeyCombo::from_stroke(&trigger.payload))
    else {
        return;
    };
    let Some(command) = keymap.in_context(context).scoped(&pressed) else {
        return;
    };
    invocations.write(CommandInvocation::new(page, command));
}

fn invoke(
    mut requests: PopulatedMessageReader<AgentRequestMessage<AgentInvokeCommand>>,
    definitions: Query<&CommandDefinition>,
    agents: Query<(Entity, &Agent, Option<&vmux_ecs::ProcessId>)>,
    user: Query<Entity, With<User>>,
) -> (Vec<CommandInvocation>, Vec<AgentCommandResponse>) {
    let mut emitted_invocations = Vec::new();
    let mut emitted_responses = Vec::new();
    for request in requests.read() {
        let args = match serde_json::Value::try_from(&request.payload.args)
            .map_err(|error| format!("invalid JSON arguments: {error}"))
            .and_then(vmux_ecs::JsonArguments::try_from)
        {
            Ok(args) => args.0,
            Err(message) => {
                emitted_responses.push(request.reply.response(AgentCommandResult::Error(message)));
                continue;
            }
        };
        let caller = match &request.origin {
            CommandOrigin::Agent {
                anchor: Some(pid), ..
            } => agents
                .iter()
                .find(|(_, _, process)| process.as_ref().is_some_and(|process| *process == pid))
                .map(|(entity, _, _)| entity),
            CommandOrigin::Agent { sid: Some(sid), .. } if !sid.is_empty() => agents
                .iter()
                .find(|(_, agent, _)| agent.sid.as_str() == sid.as_str())
                .map(|(entity, _, _)| entity),
            CommandOrigin::User => user.single().ok(),
            _ => None,
        }
        .unwrap_or(Entity::PLACEHOLDER);
        let Some(definition) = definitions.iter().find(|definition| {
            definition.id == request.payload.id
                || definition
                    .aliases
                    .iter()
                    .any(|alias| alias == &request.payload.id)
        }) else {
            emitted_responses.push(request.reply.response(AgentCommandResult::Error(format!(
                "unknown app command: {}",
                request.payload.id
            ))));
            continue;
        };
        let result = if request.origin.is_agent() {
            CommandInvocation::for_agent(definition, caller, args)
        } else {
            CommandInvocation::for_user(definition, caller, args)
        };
        match result {
            Ok(invocation) => {
                emitted_invocations.push(invocation);
                emitted_responses.push(request.reply.ok());
            }
            Err(error) => {
                emitted_responses.push(
                    request
                        .reply
                        .response(AgentCommandResult::Error(error.to_string())),
                );
            }
        }
    }
    (emitted_invocations, emitted_responses)
}

fn apply_agent_invocations(
    In((emitted_invocations, emitted_responses)): In<(
        Vec<CommandInvocation>,
        Vec<AgentCommandResponse>,
    )>,
    mut invocations: MessageWriter<CommandInvocation>,
    mut responses: MessageWriter<AgentCommandResponse>,
) {
    for invocation in emitted_invocations {
        invocations.write(invocation);
    }
    for response in emitted_responses {
        responses.write(response);
    }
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
    let now = clock.now();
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
        .insert(Deadline::<CommandSettleWake>::at(deadline));
}

fn log(
    mut reader: PopulatedMessageReader<CommandInvocation>,
    profiles: Query<(&Profile, Has<User>)>,
) {
    for invocation in reader.read() {
        let who = profiles
            .get(invocation.caller)
            .map(|(p, is_user)| format!("{} ({})", p.name, if is_user { "user" } else { "agent" }))
            .unwrap_or_else(|_| "unknown".to_string());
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
    use vmux_contract::agent::AgentRequestDispatchPlugin;
    use vmux_test::{Driver, JobWake as TestJobWake};

    use super::*;
    use crate::{Binding, Modifiers, Shortcut, Source, When};

    #[test]
    fn command_settlement_wakes_on_paced_timers_and_then_becomes_idle() {
        let mut app = Seam::app();
        let (wake, wakes) = TestJobWake::channel(64);
        app.insert_resource(wake);
        app.world_mut()
            .write_message(CommandInvocation::new(Entity::PLACEHOLDER, "settle-test"));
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
            keymap.extend(
                Source::Settings,
                [
                    Binding {
                        shortcut: Shortcut::Direct(KeyCombo {
                            key: KeyCode::KeyN,
                            modifiers: ctrl,
                        }),
                        command: "command_bar_next".to_string(),
                        when: When::parse("command-bar"),
                        repeatable: false,
                    },
                    Binding {
                        shortcut: Shortcut::Direct(KeyCombo {
                            key: KeyCode::KeyX,
                            modifiers: ctrl,
                        }),
                        command: "stack_close".to_string(),
                        when: None,
                        repeatable: false,
                    },
                ],
            );
            keymap.register(["command_bar_next", "stack_close"]);

            let mut app = App::new();
            app.add_plugins((
                bevy_app::TaskPoolPlugin::default(),
                vmux_ecs::UiIpcPlugin,
                AgentRequestDispatchPlugin,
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
                .zip(KeyCombo::from_stroke(&trigger.payload))
                .and_then(|(context, key)| keymap.in_context(context).scoped(&key))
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
