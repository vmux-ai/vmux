use std::thread;
use std::time::{Duration, Instant};

use bevy_app::App;
use bevy_ecs::system::RunSystemOnce;
use vmux_query::{Client, Key, Phase, QueryPlugin, Snapshot};

struct GreetingQuery;

fn main() {
    let mut app = App::new();
    app.add_plugins(QueryPlugin::for_query(GreetingQuery, |key: String| {
        Ok::<_, String>(format!("Hello, {key}!"))
    }));
    app.world_mut()
        .run_system_once(|mut client: Client<GreetingQuery, String, String>| {
            client.fetch("vmux".to_string());
        })
        .unwrap();

    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        app.update();
        let mut query = app.world_mut().query::<(
            &Key<GreetingQuery, String>,
            &Phase,
            &Snapshot<GreetingQuery, String>,
        )>();
        if let Some((_, Phase::Ready, snapshot)) = query.iter(app.world()).next() {
            println!("{:?}", snapshot.data);
            return;
        }
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(2));
    }
}
