use bevy_app::{App, Plugin};
#[cfg(feature = "release-flags")]
use vmux_account::flags::WriterRole;
#[cfg(feature = "release-flags")]
use vmux_ecs::bevy_ecs::name::Name;
use vmux_service::server::ServiceDaemonPlugin;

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
            vmux_remote::RemoteDomainPlugin,
            vmux_session::SessionHostPlugin,
            ServiceDaemonPlugin,
            vmux_agent::AcpServicePlugin,
        ));
    }
}
