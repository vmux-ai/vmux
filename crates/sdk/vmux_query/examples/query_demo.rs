use std::time::{Duration, Instant};

use bevy_app::App;
use bevy_ecs::system::RunSystemOnce;
use vmux_job::JobsPlugin;
use vmux_query::{
    QueryClient, QueryFetch, QueryKey, QueryPhase, QueryPlugin, QueryRuntimePlugin, QuerySnapshot,
};
use vmux_time::TimePlugin;

struct GreetingQuery;

impl QueryFetch for GreetingQuery {
    type Key = String;
    type Value = String;
    type Error = String;

    fn fetch(key: Self::Key) -> Result<Self::Value, Self::Error> {
        Ok(format!("Hello, {key}!"))
    }
}

fn main() {
    let mut app = App::new();
    app.add_plugins((
        TimePlugin,
        JobsPlugin,
        QueryRuntimePlugin,
        QueryPlugin::<GreetingQuery>::default(),
    ));
    app.world_mut()
        .run_system_once(|mut client: QueryClient<GreetingQuery>| {
            client.fetch("vmux".to_string());
        })
        .unwrap();

    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        app.update();
        let mut query = app.world_mut().query::<(
            &QueryKey<GreetingQuery>,
            &QueryPhase,
            &QuerySnapshot<GreetingQuery>,
        )>();
        if let Some((_, QueryPhase::Ready, snapshot)) = query.iter(app.world()).next() {
            println!("{:?}", snapshot.data);
            return;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(2));
    }
}
