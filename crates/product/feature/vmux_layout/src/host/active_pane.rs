use crate::pane::LeafPane;
use crate::stack::ComputeFocusSet;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::Commands;
pub use vmux_contract::layout::stack::{
    ActivatePane, ActiveStack, FocusedStack, LocalActiveStackBundle, ProfileId,
};

pub struct ActivePanePlugin;

impl Plugin for ActivePanePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<ActivatePane>()
            .add_systems(Startup, spawn_local)
            .add_systems(
                Update,
                (apply_requests, prune_entities)
                    .chain()
                    .after(ComputeFocusSet),
            );
    }
}

fn spawn_local(mut commands: Commands) {
    commands.spawn(LocalActiveStackBundle::from(ActiveStack::default()));
}

fn apply_requests(
    mut reader: PopulatedMessageReader<ActivatePane>,
    mut profiles: Query<(&ProfileId, &mut ActiveStack)>,
    mut commands: Commands,
) {
    let mut pending = Vec::<(ProfileId, ActiveStack)>::new();
    for request in reader.read() {
        let mut applied = false;
        for (profile, mut active) in &mut profiles {
            if *profile != request.profile {
                continue;
            }
            *active = request.active;
            applied = true;
            break;
        }
        if applied {
            continue;
        }
        for (profile, active) in &mut pending {
            if *profile != request.profile {
                continue;
            }
            *active = request.active;
            applied = true;
            break;
        }
        if !applied {
            pending.push((request.profile.clone(), request.active));
        }
    }
    for (profile, active) in pending {
        let name = match profile.agent.as_deref() {
            None => "Local active pane".to_string(),
            Some(id) => format!("Agent active pane: {id}"),
        };
        commands.spawn((Name::new(name), profile, active));
    }
}

fn prune_entities(
    mut profiles: Populated<(Entity, &ProfileId, &mut ActiveStack)>,
    panes: Query<(), LeafPane>,
    stacks: Query<
        &ChildOf,
        (
            With<crate::stack::Stack>,
            Without<crate::presentation::Retiring>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, profile, mut active) in &mut profiles {
        if profile.agent.is_some() && !active.pane.is_some_and(|pane| panes.contains(pane)) {
            commands.entity(entity).despawn();
            continue;
        }
        if let Some(stack) = active.stack {
            let valid = stacks
                .get(stack)
                .is_ok_and(|parent| active.pane == Some(parent.parent()));
            if !valid {
                active.stack = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pane::Pane;

    #[test]
    fn apply_sets_per_profile_without_cross_contamination() {
        let mut app = App::new();
        app.add_plugins(ActivePanePlugin);

        let (user_pane, agent_pane) = {
            let world = app.world_mut();
            (world.spawn(Pane).id(), world.spawn(Pane).id())
        };
        app.world_mut().write_message(ActivatePane {
            profile: ProfileId::default(),
            active: ActiveStack {
                tab: None,
                pane: Some(user_pane),
                stack: None,
            },
        });
        app.world_mut().write_message(ActivatePane {
            profile: ProfileId::from("a1"),
            active: ActiveStack {
                tab: None,
                pane: Some(agent_pane),
                stack: None,
            },
        });
        app.update();

        let mut profiles = app.world_mut().query::<(&ProfileId, &ActiveStack)>();
        let local = profiles
            .iter(app.world())
            .find_map(|(profile, active)| profile.agent.is_none().then_some(*active))
            .unwrap();
        let agent = profiles
            .iter(app.world())
            .find_map(|(profile, active)| (*profile == ProfileId::from("a1")).then_some(*active))
            .unwrap();
        assert_eq!(local.pane, Some(user_pane));
        assert_eq!(agent.pane, Some(agent_pane));
    }

    #[test]
    fn agent_activation_does_not_touch_local() {
        let mut app = App::new();
        app.add_plugins(ActivePanePlugin);
        app.update();

        let agent_pane = app.world_mut().spawn(Pane).id();
        app.world_mut().write_message(ActivatePane {
            profile: ProfileId::from("a1"),
            active: ActiveStack {
                tab: None,
                pane: Some(agent_pane),
                stack: None,
            },
        });
        app.update();

        let mut profiles = app.world_mut().query::<(&ProfileId, &ActiveStack)>();
        let local = profiles
            .iter(app.world())
            .find_map(|(profile, active)| profile.agent.is_none().then_some(*active))
            .unwrap();
        let agent = profiles
            .iter(app.world())
            .find_map(|(profile, active)| (*profile == ProfileId::from("a1")).then_some(*active))
            .unwrap();
        assert_eq!(local.pane, None);
        assert_eq!(agent.pane, Some(agent_pane));
    }
}
