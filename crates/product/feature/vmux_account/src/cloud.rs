use bevy_app::App;

mod credentials;
pub(crate) mod transport;

pub struct AccountCloudPlugin;

impl bevy_app::Plugin for AccountCloudPlugin {
    fn build(&self, app: &mut App) {
        #[cfg(feature = "profile-sync")]
        app.add_plugins(crate::sync_runtime::ProfileSyncPlugin);
        app.add_plugins((
            crate::availability::AvailabilityPlugin,
            transport::TransportPlugin,
            crate::control::ControlBrokerPlugin,
            crate::relay::RelayAssertionPlugin,
            credentials::CredentialsPlugin,
        ));
    }
}
