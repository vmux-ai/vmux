use std::collections::HashSet;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_time::Real;
use bevy_time::prelude::*;
use bevy_window::prelude::*;
#[cfg(test)]
use vmux_api::protocol::AgentRequest;
use vmux_api::protocol::{AgentPayload, AgentTurnEnded, ProcessId};
use vmux_contract::ComputeFocusSet;
use vmux_contract::agent::AgentRequestReady;
#[cfg(test)]
use vmux_contract::layout::stack::{ActiveStack, LocalActiveStackBundle};
use vmux_contract::layout::stack::{FocusedStack, Stack};
use vmux_contract::notify::{AgentAttention, AgentDoneUnseen, BellReceived, OsNotify};
use vmux_contract::team::{Agent, Profile};
use vmux_transport::ServiceMessageSet;

#[cfg(test)]
use crate::host::event::AgentRequestInput;
use vmux_contract::session::SessionId;

pub(super) struct AttentionPlugin;

impl Plugin for AttentionPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<BellReceived>()
            .add_message::<AgentAttention>()
            .add_message::<OsNotify>()
            .add_systems(
                Update,
                (
                    bell,
                    notify_turn_ended
                        .in_set(TurnEndedSet)
                        .after(vmux_contract::agent::AgentRequestDispatchSet)
                        .after(ServiceMessageSet),
                )
                    .chain()
                    .after(ComputeFocusSet),
            )
            .add_systems(
                Update,
                (mark_done, clear_done)
                    .chain()
                    .after(ComputeFocusSet)
                    .after(super::tidy::TidySet)
                    .after(TurnEndedSet),
            );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct TurnEndedSet;

#[derive(Component)]
#[component(storage = "SparseSet")]
struct LastAttentionNotified(f64);

impl LastAttentionNotified {
    const DEDUP_WINDOW_SECS: f64 = 3.0;
}

#[derive(Component)]
#[component(storage = "SparseSet")]
struct PreviouslyFocusedStack;

fn bell(
    mut reader: PopulatedMessageReader<BellReceived>,
    mut attention: MessageWriter<AgentAttention>,
    agents: Query<(Entity, &ProcessId), With<Agent>>,
) {
    for ev in reader.read() {
        if let Some((entity, _)) = agents.iter().find(|(_, pid)| **pid == ev.process_id) {
            attention.write(AgentAttention {
                entity,
                title: None,
                body: None,
            });
        }
    }
}

fn mark_done(
    mut reader: PopulatedMessageReader<AgentAttention>,
    mut notify: MessageWriter<OsNotify>,
    windows: Query<&Window, With<bevy_window::PrimaryWindow>>,
    focused: FocusedStack,
    targets: Query<(
        Option<&Profile>,
        Option<&SessionId>,
        Option<&Agent>,
        Option<&LastAttentionNotified>,
        Has<Stack>,
        Option<&ChildOf>,
    )>,
    real_time: Option<Res<Time<Real>>>,
    virtual_time: Option<Res<Time>>,
    mut commands: Commands,
) {
    let foreground = windows
        .iter()
        .next()
        .is_some_and(|window| window.focused && window.visible);
    let now = real_time
        .as_deref()
        .map(Time::elapsed_secs_f64)
        .or_else(|| virtual_time.as_deref().map(Time::elapsed_secs_f64))
        .unwrap_or(0.0);
    let mut notified_this_frame = HashSet::new();
    for att in reader.read() {
        let Ok((profile, session, agent, last, is_stack, child_of)) = targets.get(att.entity)
        else {
            continue;
        };
        let stack = if is_stack {
            Some(att.entity)
        } else {
            child_of.map(ChildOf::parent)
        };
        if foreground && focused.stack == stack {
            commands.entity(att.entity).try_remove::<AgentDoneUnseen>();
            continue;
        }
        commands.entity(att.entity).try_insert(AgentDoneUnseen);
        let recently_notified = !notified_this_frame.insert(att.entity)
            || last.is_some_and(|last| now - last.0 < LastAttentionNotified::DEDUP_WINDOW_SECS);
        if recently_notified {
            continue;
        }
        commands
            .entity(att.entity)
            .try_insert(LastAttentionNotified(now));
        let (name, sid) = match profile {
            Some(profile) => {
                let sid = session
                    .map(|s| s.0.clone())
                    .filter(|s| !s.is_empty())
                    .or_else(|| agent.map(|a| a.sid.clone()).filter(|s| !s.is_empty()))
                    .unwrap_or_default();
                (profile.name.clone(), sid)
            }
            None => ("Agent".to_string(), String::new()),
        };
        let short_sid: String = sid.chars().take(8).collect();
        let title = att
            .title
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| format!("{name} finished"));
        let body = att
            .body
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| {
                if short_sid.is_empty() {
                    String::new()
                } else {
                    format!("session {short_sid}")
                }
            });
        notify.write(OsNotify { title, body });
    }
}

fn clear_done(
    done: Query<(Entity, Has<Stack>, Option<&ChildOf>), With<AgentDoneUnseen>>,
    previous: Query<Entity, With<PreviouslyFocusedStack>>,
    windows: Query<&Window, With<bevy_window::PrimaryWindow>>,
    focused: FocusedStack,
    mut commands: Commands,
) {
    let foreground = windows
        .iter()
        .next()
        .is_some_and(|window| window.focused && window.visible);
    let current = if foreground { focused.stack } else { None };
    let prev = previous.iter().next();
    if current == prev {
        return;
    }
    for entity in &previous {
        commands.entity(entity).remove::<PreviouslyFocusedStack>();
    }
    let Some(stack) = current else {
        return;
    };
    commands.entity(stack).insert(PreviouslyFocusedStack);
    for (entity, is_stack, child_of) in &done {
        let entity_stack = if is_stack {
            Some(entity)
        } else {
            child_of.map(ChildOf::parent)
        };
        if entity_stack == Some(stack) {
            commands.entity(entity).remove::<AgentDoneUnseen>();
        }
    }
}

fn notify_turn_ended(
    mut reader: PopulatedMessageReader<AgentRequestReady>,
    agents: Query<(Entity, &ProcessId), With<Agent>>,
    mut attention: MessageWriter<AgentAttention>,
) {
    for request in reader.read() {
        let Ok(AgentPayload(Some(command))) =
            AgentPayload::<Option<AgentTurnEnded>>::try_from(&request.request)
        else {
            continue;
        };
        let anchor = &command.anchor;
        if let Some((entity, _)) = agents.iter().find(|(_, pid)| *pid == anchor) {
            attention.write(AgentAttention {
                entity,
                title: None,
                body: None,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::event::CommandOrigin;
    use bevy_window::Window;

    struct AttentionFixture(App);

    impl AttentionFixture {
        fn new() -> Self {
            let mut app = App::new();
            app.add_plugins((
                (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
                vmux_contract::agent::AgentRequestDispatchPlugin,
                vmux_contract::layout::LayoutContractPlugin,
                AttentionPlugin,
            ))
            .add_message::<AgentRequestInput>();
            app.world_mut()
                .spawn(LocalActiveStackBundle::from(ActiveStack::default()));
            Self(app)
        }

        fn spawn_agent_with_pid(&mut self, pid: ProcessId) -> Entity {
            self.0
                .world_mut()
                .spawn((
                    Agent {
                        sid: "s".to_string(),
                    },
                    pid,
                ))
                .id()
        }

        fn spawn_agent_in_stack(&mut self) -> (Entity, Entity) {
            let stack = self.0.world_mut().spawn(Stack::default()).id();
            let agent = self
                .0
                .world_mut()
                .spawn((Profile::registry("Agent", "test-agent"), ChildOf(stack)))
                .id();
            (agent, stack)
        }

        fn set_window(&mut self, focused: bool) {
            self.0.world_mut().spawn((
                Window {
                    focused,
                    visible: true,
                    ..Default::default()
                },
                bevy_window::PrimaryWindow,
            ));
        }

        fn focus_stack(&mut self, stack: Entity) {
            let world = self.0.world_mut();
            let mut query = world.query::<&mut ActiveStack>();
            query.single_mut(world).unwrap().stack = Some(stack);
        }

        fn send_attention(&mut self, entity: Entity) {
            self.0
                .world_mut()
                .resource_mut::<bevy_ecs::message::Messages<AgentAttention>>()
                .write(AgentAttention {
                    entity,
                    title: None,
                    body: None,
                });
        }

        fn send_turn_ended(&mut self, anchor: ProcessId) {
            self.0
                .world_mut()
                .resource_mut::<bevy_ecs::message::Messages<AgentRequestInput>>()
                .write(AgentRequestInput {
                    request_id: vmux_api::protocol::AgentRequestId::new(),
                    origin: CommandOrigin::Agent {
                        sid: None,
                        anchor: Some(anchor),
                    },
                    request: AgentRequest::try_from(AgentPayload(&AgentTurnEnded { anchor }))
                        .unwrap(),
                });
        }

        fn attentions(&self) -> Vec<Entity> {
            let messages = self
                .0
                .world()
                .resource::<bevy_ecs::message::Messages<AgentAttention>>();
            let mut cursor = messages.get_cursor();
            cursor.read(messages).map(|a| a.entity).collect()
        }

        fn os_notify_count(&self) -> usize {
            let messages = self
                .0
                .world()
                .resource::<bevy_ecs::message::Messages<OsNotify>>();
            let mut cursor = messages.get_cursor();
            cursor.read(messages).count()
        }
    }

    #[test]
    fn turn_ended_resolves_to_agent_attention() {
        let mut fixture = AttentionFixture::new();
        let pid = ProcessId::default();
        let agent = fixture.spawn_agent_with_pid(pid);
        fixture.send_turn_ended(pid);
        fixture.0.update();
        assert_eq!(fixture.attentions(), vec![agent]);
    }

    #[test]
    fn turn_ended_unknown_anchor_emits_nothing() {
        let mut fixture = AttentionFixture::new();
        let _agent = fixture.spawn_agent_with_pid(ProcessId::default());
        fixture.send_turn_ended(ProcessId::default());
        fixture.0.update();
        assert!(fixture.attentions().is_empty());
    }

    #[test]
    fn bell_resolves_to_agent_attention() {
        let mut fixture = AttentionFixture::new();
        let pid = ProcessId::default();
        let agent = fixture.spawn_agent_with_pid(pid);
        fixture
            .0
            .world_mut()
            .resource_mut::<bevy_ecs::message::Messages<BellReceived>>()
            .write(BellReceived { process_id: pid });
        fixture.0.update();
        assert_eq!(fixture.attentions(), vec![agent]);
    }

    #[test]
    fn bell_unknown_process_id_emits_nothing() {
        let mut fixture = AttentionFixture::new();
        let _agent = fixture.spawn_agent_with_pid(ProcessId::default());
        fixture
            .0
            .world_mut()
            .resource_mut::<bevy_ecs::message::Messages<BellReceived>>()
            .write(BellReceived {
                process_id: ProcessId::default(),
            });
        fixture.0.update();
        assert!(fixture.attentions().is_empty());
    }

    #[test]
    fn done_notifies_and_marks_when_backgrounded() {
        let mut fixture = AttentionFixture::new();
        let (agent, _stack) = fixture.spawn_agent_in_stack();
        fixture.set_window(false);
        fixture.send_attention(agent);
        fixture.0.update();
        assert!(fixture.0.world().get::<AgentDoneUnseen>(agent).is_some());
        assert_eq!(fixture.os_notify_count(), 1);
    }

    #[test]
    fn focused_child_agent_does_not_notify_or_mark() {
        let mut fixture = AttentionFixture::new();
        let (agent, stack) = fixture.spawn_agent_in_stack();
        fixture.set_window(true);
        fixture.focus_stack(stack);
        fixture.0.update();
        fixture.send_attention(agent);
        fixture.0.update();
        assert!(
            fixture.0.world().get::<AgentDoneUnseen>(agent).is_none(),
            "focused agent has no unseen marker"
        );
        assert_eq!(fixture.os_notify_count(), 0, "no banner when foreground");
    }

    #[test]
    fn focused_stack_agent_does_not_notify_or_mark() {
        let mut fixture = AttentionFixture::new();
        let stack = fixture
            .0
            .world_mut()
            .spawn((Stack::default(), Profile::registry("Agent", "test-agent")))
            .id();
        fixture.set_window(true);
        fixture.focus_stack(stack);
        fixture.0.update();
        fixture.send_attention(stack);
        fixture.0.update();
        assert!(
            fixture.0.world().get::<AgentDoneUnseen>(stack).is_none(),
            "focused stack agent has no unseen marker"
        );
        assert_eq!(fixture.os_notify_count(), 0, "no banner when foreground");
    }

    #[test]
    fn clear_removes_marker_from_focused_stack_agent() {
        let mut fixture = AttentionFixture::new();
        let stack = fixture.0.world_mut().spawn(Stack::default()).id();
        fixture.set_window(true);
        fixture
            .0
            .world_mut()
            .entity_mut(stack)
            .insert(AgentDoneUnseen);
        fixture.0.update();
        assert!(fixture.0.world().get::<AgentDoneUnseen>(stack).is_some());
        fixture.focus_stack(stack);
        fixture.0.update();
        assert!(fixture.0.world().get::<AgentDoneUnseen>(stack).is_none());
    }

    #[test]
    fn mark_done_ignores_despawned_agent_without_panicking_or_notifying() {
        let mut fixture = AttentionFixture::new();
        let (agent, _stack) = fixture.spawn_agent_in_stack();
        fixture.set_window(false);
        fixture.send_attention(agent);
        fixture.0.world_mut().entity_mut(agent).despawn();
        fixture.0.update();
        assert_eq!(fixture.os_notify_count(), 0);
    }
}
