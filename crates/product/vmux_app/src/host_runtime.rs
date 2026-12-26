use bevy_app::{App, Plugin};

pub struct SessionHostRuntimePlugin;

impl Plugin for SessionHostRuntimePlugin {
    fn build(&self, app: &mut App) {
        #[cfg(feature = "release-flags")]
        {
            let world = app.world_mut();
            if let Some(mut role) = world
                .query::<&mut vmux_account::flags::WriterRole>()
                .iter_mut(world)
                .next()
            {
                *role = vmux_account::flags::WriterRole::Daemon;
            } else {
                world.spawn((
                    bevy_ecs::name::Name::new("Flag writer role"),
                    vmux_account::flags::WriterRole::Daemon,
                ));
            }
        }
        app.add_plugins((
            vmux_remote::RemoteDomainPlugin,
            vmux_session::SessionHostPlugin,
            vmux_service::server::ServiceDaemonPlugin,
            vmux_acp::AcpServicePlugin,
        ));
    }
}
