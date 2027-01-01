use bevy_app::{App, Plugin};
#[cfg(feature = "release-flags")]
use vmux_account::flags::WriterRole;
#[cfg(feature = "release-flags")]
use vmux_ecs::bevy_ecs::name::Name;

pub struct SessionHostRuntimePlugin;

impl Plugin for SessionHostRuntimePlugin {
    fn build(&self, app: &mut App) {
        #[cfg(feature = "release-flags")]
        {
            let world = app.world_mut();
            if let Some(mut role) = world.query::<&mut WriterRole>().iter_mut(world).next() {
                *role = WriterRole::Daemon;
            } else {
                world.spawn((Name::new("Flag writer role"), WriterRole::Daemon));
            }
        }
        app.add_plugins((
            vmux_remote::RemotePlugin { host: false },
            vmux_session::SessionHostPlugin,
            vmux_service::ServicePlugin {
                client: false,
                daemon: true,
                ..Default::default()
            },
            vmux_agent::AcpServicePlugin,
        ));
    }
}
