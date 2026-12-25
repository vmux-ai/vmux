use bevy_app::{App, Startup, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::prelude::{Commands, Component};
use vmux_api::page::UiStateEmit;
use vmux_api::team::{TeamMemberRow, TeamUiState};

pub struct RosterPlugin;

impl bevy_app::Plugin for RosterPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<Members>()
            .add_message::<RepublishTeam>()
            .add_message::<UiStateEmit>()
            .add_observer(project)
            .add_systems(Startup, spawn)
            .add_systems(
                Update,
                (receive.run_if(on_message::<Members>), ApplyDeferred, emit).chain(),
            );
    }
}

#[derive(Component, Message, Clone, Default, PartialEq)]
#[component(immutable)]
pub struct Members(pub Vec<TeamMemberRow>);

#[derive(Component, Default)]
pub struct Team(pub TeamUiState);

#[derive(Component)]
struct Runtime;

#[derive(Message)]
pub struct RepublishTeam;

fn spawn(mut commands: Commands) {
    commands.spawn((Runtime, Members::default(), Team::default()));
}

fn receive(
    mut messages: MessageReader<Members>,
    runtimes: Query<(Entity, &Members), With<Runtime>>,
    mut commands: Commands,
) {
    let Ok((entity, current)) = runtimes.single() else {
        return;
    };
    let mut latest = None;
    for update in messages.read() {
        latest = Some(update);
    }
    if let Some(update) = latest
        && current != update
    {
        commands.entity(entity).insert(update.clone());
    }
}

fn project(
    trigger: On<Insert<Members>>,
    mut runtimes: Query<(&Members, &mut Team), With<Runtime>>,
) {
    let Ok((members, mut team)) = runtimes.get_mut(trigger.entity) else {
        return;
    };
    *team = Team::from((members.0.clone(), Vec::new()));
}

fn emit(
    mut refreshes: MessageReader<RepublishTeam>,
    runtimes: Query<Ref<Team>, With<Runtime>>,
    mut emits: MessageWriter<UiStateEmit>,
) {
    let refresh = refreshes.read().count() > 0;
    let Ok(team) = runtimes.single() else {
        return;
    };
    if !refresh && !team.is_changed() {
        return;
    }
    let Some(emit) = UiStateEmit::from_state(&team.0) else {
        return;
    };
    emits.write(emit);
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Started(App);

    impl Started {
        fn with(members: Vec<TeamMemberRow>) -> Self {
            let mut app = App::new();
            app.add_plugins(RosterPlugin);
            app.update();
            let mut started = Self(app);
            started.reroster(members);
            started
        }

        fn team(&self) -> &TeamUiState {
            &self
                .0
                .world()
                .iter_entities()
                .find_map(|entity| entity.get::<Team>())
                .expect("team runtime")
                .0
        }

        fn reroster(&mut self, members: Vec<TeamMemberRow>) {
            self.0.world_mut().write_message(Members(members));
            self.0.update();
        }

        fn member(name: &str) -> TeamMemberRow {
            TeamMemberRow {
                name: name.to_string(),
                ..TeamMemberRow::default()
            }
        }
    }

    #[test]
    fn the_payload_follows_the_roster_it_was_built_from() {
        let mut started = Started::with(Vec::new());
        assert!(started.team().members.is_empty());

        started.reroster(vec![Started::member("ada"), Started::member("grace")]);
        let names: Vec<&str> = started
            .team()
            .members
            .iter()
            .map(|m| m.name.as_str())
            .collect();
        assert_eq!(names, ["ada", "grace"], "in the order the Mac gave them");
        let agents: Vec<&str> = started
            .team()
            .agents
            .iter()
            .map(|agent| agent.member.name.as_str())
            .collect();
        assert_eq!(agents, ["ada", "grace"]);

        started.reroster(Vec::new());
        assert!(
            started.team().members.is_empty(),
            "a member who left has to leave the page too"
        );
    }
}
