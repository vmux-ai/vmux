use bevy_app::{App, Plugin};

pub use domain::RemoteDomainSet;
#[cfg(feature = "host")]
pub use host::AccountStatus;

mod domain;
#[cfg(feature = "host")]
mod host;

#[vmux_manifest::manifest("../vmux.ron")]
pub struct Feature;

#[derive(Clone, Copy, Debug)]
pub struct RemotePlugin {
    pub host: bool,
}

impl Default for RemotePlugin {
    fn default() -> Self {
        Self {
            host: cfg!(feature = "host"),
        }
    }
}

impl Plugin for RemotePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(domain::DomainPlugin);
        #[cfg(feature = "host")]
        if self.host {
            app.add_plugins(host::HostPlugin);
        }
    }
}
