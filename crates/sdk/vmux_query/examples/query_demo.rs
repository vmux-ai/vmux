use std::time::{Duration, Instant};

use bevy_app::App;
use bevy_ecs::system::RunSystemOnce;
use vmux_job::JobsPlugin;
use vmux_query::{
    QueryClient, QueryKey, QueryPhase, QueryPlugin, QueryRuntimePlugin, QuerySnapshot,
};
use vmux_time::TimePlugin;

struct GreetingQuery;

fn main() {
    let mut app = App::new();
    app.add_plugins((
        TimePlugin,
        JobsPlugin,
        QueryRuntimePlugin,
        QueryPlugin::<GreetingQuery, String, String>::new(|key| Ok(format!("Hello, {key}!"))),
    ));
    app.world_mut()
        .run_system_once(|mut client: QueryClient<GreetingQuery, String, String>| {
            client.fetch("vmux".to_string());
        })
        .unwrap();

    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        app.update();
        let mut query = app.world_mut().query::<(
            &QueryKey<GreetingQuery, String>,
            &QueryPhase,
            &QuerySnapshot<GreetingQuery, String>,
        )>();
        if let Some((_, QueryPhase::Ready, snapshot)) = query.iter(app.world()).next() {
            println!("{:?}", snapshot.data);
            return;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(2));
    }
}
