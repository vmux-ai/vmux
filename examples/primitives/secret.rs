use bevy_app::App;
use bevy_ecs::message::Messages;
use bevy_ecs::prelude::*;
use vmux_secret::{
    DefaultStore, DeleteRequest, Deleted, GetRequest, Key, Loaded, SecretPlugin, SetRequest,
    Stored, Value,
};

fn main() {
    let mut app = App::new();
    app.add_plugins(SecretPlugin::memory());

    let store = app
        .world_mut()
        .query_filtered::<Entity, With<DefaultStore>>()
        .single(app.world())
        .expect("default secret store");

    let key = Key::try_from(("vmux.demo", "api-token")).expect("valid secret key");

    app.world_mut().write_message(SetRequest {
        store,
        key: key.clone(),
        value: Value::from("demo-token-42"),
    });
    app.update();
    for event in app.world_mut().resource_mut::<Messages<Stored>>().drain() {
        println!("stored: {}:{}", event.key.service, event.key.account);
    }

    app.world_mut().write_message(GetRequest {
        store,
        key: key.clone(),
    });
    app.update();
    for event in app.world_mut().resource_mut::<Messages<Loaded>>().drain() {
        let present = event.value.is_some();
        println!(
            "loaded: {}:{} present={present} debug={:?}",
            event.key.service, event.key.account, event.value
        );
    }

    app.world_mut().write_message(DeleteRequest {
        store,
        key: key.clone(),
    });
    app.update();
    for event in app.world_mut().resource_mut::<Messages<Deleted>>().drain() {
        println!("deleted: {}:{}", event.key.service, event.key.account);
    }
}
