use bevy_ecs::prelude::*;
use vmux_sdk::prelude::*;

pub struct GreetingQuery;

#[derive(Resource, Default)]
pub struct LatestGreeting(pub Option<String>);

pub struct GreetingQueryPlugin;

impl Plugin for GreetingQueryPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<LatestGreeting>()
            .add_plugins(QueryPlugin::<GreetingQuery, String, String>::new(|key| {
                Ok(format!("Hello, {key}!"))
            }))
            .add_systems(Startup, spawn_greeting_query)
            .add_systems(Update, project_greeting.after(QuerySet::Collect));
    }
}

fn spawn_greeting_query(mut commands: Commands) {
    commands.spawn(QuerySubscription::<GreetingQuery, String> {
        key: "vmux".into(),
        ..Default::default()
    });
}

fn project_greeting(
    entries: Query<(&QueryPhase, &QuerySnapshot<GreetingQuery, String>)>,
    mut latest: ResMut<LatestGreeting>,
) {
    for (phase, snapshot) in &entries {
        if *phase == QueryPhase::Ready {
            latest.0 = snapshot.data.clone();
        }
    }
}
