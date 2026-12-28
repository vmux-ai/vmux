use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_contract::layout::space::{Space, SpaceId};
use vmux_contract::layout::window::{FocusedWindow, Main, WindowHierarchy};
use vmux_ecs::{Active, DomainSet, Order, PipelinePlugin, UiEvent};

use crate::event::SpaceAttachRequest;

pub(super) struct SpaceNavigationPlugin;

impl Plugin for SpaceNavigationPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            PipelinePlugin,
            vmux_feature::command::CommandMessagePlugin {
                registrations: &[
                    SpaceLastRequest::COMMAND_MESSAGE,
                    SpaceCyclePrevRequest::COMMAND_MESSAGE,
                    SpaceCycleNextRequest::COMMAND_MESSAGE,
                ],
            },
        ))
        .add_message::<SpaceLastRequest>()
        .add_message::<SpaceCyclePrevRequest>()
        .add_message::<SpaceCycleNextRequest>()
        .add_systems(Update, (select_last, cycle).in_set(DomainSet::Domain))
        .add_systems(PostUpdate, track_last_active);
    }
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct LastActiveSpace {
    pub current: Option<String>,
    pub previous: Option<String>,
}

#[vmux_feature::command::command("space_last")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct SpaceLastRequest;

#[vmux_feature::command::command("space_cycle_prev")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct SpaceCyclePrevRequest;

#[vmux_feature::command::command("space_cycle_next")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct SpaceCycleNextRequest;

fn track_last_active(
    mut mains: Query<(Entity, Option<&mut LastActiveSpace>), With<Main>>,
    spaces: Query<(&SpaceId, Has<Active>, &ChildOf), With<Space>>,
    mut commands: Commands,
) {
    for (main, history) in &mut mains {
        let Some((active_id, _, _)) = spaces
            .iter()
            .find(|(_, active, parent)| *active && parent.parent() == main)
        else {
            continue;
        };
        match history {
            Some(mut history) => {
                if history.current.as_deref() != Some(active_id.0.as_str()) {
                    let old_current = history.current.take();
                    let old_exists = old_current.as_deref().is_some_and(|id| {
                        spaces
                            .iter()
                            .any(|(sid, _, parent)| parent.parent() == main && sid.0 == id)
                    });
                    if old_exists {
                        history.previous = old_current;
                    } else if history.previous.as_deref() == Some(active_id.0.as_str())
                        || !history.previous.as_deref().is_some_and(|id| {
                            spaces
                                .iter()
                                .any(|(sid, _, parent)| parent.parent() == main && sid.0 == id)
                        })
                    {
                        history.previous = None;
                    }
                    history.current = Some(active_id.0.clone());
                }
            }
            None => {
                commands.entity(main).insert(LastActiveSpace {
                    current: Some(active_id.0.clone()),
                    previous: None,
                });
            }
        }
    }
}

fn select_last(
    mut reader: PopulatedMessageReader<SpaceLastRequest>,
    focused: FocusedWindow,
    hierarchy: WindowHierarchy,
    histories: Query<(Entity, Option<&LastActiveSpace>), With<Main>>,
    spaces: Query<(&SpaceId, Has<Active>, &ChildOf), With<Space>>,
    mut commands: Commands,
) {
    for _ in reader.read() {
        let Some(window) = focused.entity() else {
            continue;
        };
        let Some((main, Some(history))) = histories
            .iter()
            .find(|(main, _)| hierarchy.get(*main) == Some(window))
        else {
            continue;
        };
        let Some(previous) = history.previous.as_deref() else {
            continue;
        };
        let active_id = spaces
            .iter()
            .find(|(_, active, parent)| *active && parent.parent() == main)
            .map(|(id, _, _)| id.0.as_str());
        if active_id == Some(previous) {
            continue;
        }
        if !spaces.iter().any(|(id, _, _)| id.0 == previous) {
            continue;
        }
        commands.trigger(UiEvent {
            page: Entity::PLACEHOLDER,
            payload: SpaceAttachRequest {
                space_id: previous.to_string(),
            },
        });
    }
}

fn cycle(
    mut prev_reader: MessageReader<SpaceCyclePrevRequest>,
    mut next_reader: MessageReader<SpaceCycleNextRequest>,
    mains: Query<Entity, With<Main>>,
    focused: FocusedWindow,
    hierarchy: WindowHierarchy,
    spaces: Query<(&SpaceId, Has<Active>, Option<&Order>, &ChildOf), With<Space>>,
    mut commands: Commands,
) {
    let prev_count = prev_reader.read().count();
    let next_count = next_reader.read().count();
    if prev_count == 0 && next_count == 0 {
        return;
    }
    let Some(window) = focused.entity() else {
        return;
    };
    let Some(main) = mains
        .iter()
        .find(|main| hierarchy.get(*main) == Some(window))
    else {
        return;
    };
    let mut ordered = spaces
        .iter()
        .filter(|(_, _, _, parent)| parent.parent() == main)
        .map(|(id, active, order, _)| (order.map_or(u32::MAX, |o| o.0), id.0.clone(), active))
        .collect::<Vec<_>>();
    ordered.sort_by(|left, right| left.0.cmp(&right.0).then_with(|| left.1.cmp(&right.1)));
    ordered.dedup_by(|left, right| left.1 == right.1);
    if ordered.len() < 2 {
        return;
    }
    let Some(current) = ordered.iter().position(|(_, _, active)| *active) else {
        return;
    };
    let delta = next_count as isize - prev_count as isize;
    let index = (current as isize + delta).rem_euclid(ordered.len() as isize) as usize;
    let target = &ordered[index].1;
    commands.trigger(UiEvent {
        page: Entity::PLACEHOLDER,
        payload: SpaceAttachRequest {
            space_id: target.clone(),
        },
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_window::Window;
    use vmux_contract::layout::TabLayoutSpawnRequest;
    use vmux_contract::layout::window::Main;

    use crate::host::plugin::lifecycle::SpaceLifecyclePlugin;
    use crate::settings::{GlobalStartupUrl, SpaceConfig};

    fn nav_app() -> (App, Entity) {
        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            bevy_time::TimePlugin,
            SpaceLifecyclePlugin,
            SpaceNavigationPlugin,
        ))
        .add_message::<TabLayoutSpawnRequest>();
        app.world_mut()
            .spawn((SpaceConfig::default(), GlobalStartupUrl::default()));
        let window = app.world_mut().spawn((Window::default(), Active)).id();
        let root = app
            .world_mut()
            .spawn(vmux_contract::layout::window::WindowHost(window))
            .id();
        let main = app.world_mut().spawn((Main, ChildOf(root))).id();
        for (idx, (id, active)) in [("s1", true), ("s2", false), ("s3", false)]
            .into_iter()
            .enumerate()
        {
            let mut entity = app.world_mut().spawn((
                vmux_contract::layout::space::SpaceBundle::default(),
                SpaceId(id.into()),
                Name::new(id),
                Order(idx as u32),
                ChildOf(main),
            ));
            if active {
                entity.insert(Active);
            }
        }
        app.update();
        (app, main)
    }

    fn active_space_id(app: &mut App) -> String {
        app.world_mut()
            .query_filtered::<&SpaceId, (With<Space>, With<Active>)>()
            .single(app.world())
            .expect("active space")
            .0
            .clone()
    }

    #[test]
    fn space_cycle_wraps_and_space_last_toggles_mru() {
        let (mut app, _) = nav_app();
        assert_eq!(active_space_id(&mut app), "s1");

        app.world_mut().write_message(SpaceCycleNextRequest);
        app.update();
        assert_eq!(active_space_id(&mut app), "s2");

        app.world_mut().write_message(SpaceLastRequest);
        app.update();
        assert_eq!(active_space_id(&mut app), "s1");

        app.world_mut().write_message(SpaceCyclePrevRequest);
        app.update();
        assert_eq!(active_space_id(&mut app), "s3");

        app.world_mut().write_message(SpaceLastRequest);
        app.update();
        assert_eq!(active_space_id(&mut app), "s1");
    }

    #[test]
    fn deleting_current_space_retains_surviving_previous_space() {
        let (mut app, _) = nav_app();
        app.world_mut().write_message(SpaceCycleNextRequest);
        app.update();
        assert_eq!(active_space_id(&mut app), "s2");

        let (s2, s3) = {
            let mut query = app
                .world_mut()
                .query_filtered::<(Entity, &SpaceId), With<Space>>();
            let mut s2 = None;
            let mut s3 = None;
            for (entity, id) in query.iter(app.world()) {
                if id.0 == "s2" {
                    s2 = Some(entity);
                } else if id.0 == "s3" {
                    s3 = Some(entity);
                }
            }
            (s2.unwrap(), s3.unwrap())
        };
        app.world_mut().entity_mut(s2).despawn();
        app.world_mut().entity_mut(s3).insert(Active);
        app.update();
        assert_eq!(active_space_id(&mut app), "s3");

        app.world_mut().write_message(SpaceLastRequest);
        app.update();
        assert_eq!(active_space_id(&mut app), "s1");
    }
}
