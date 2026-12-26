#[cfg(feature = "local")]
use std::fs::OpenOptions;
#[cfg(feature = "local")]
use std::os::unix::fs::OpenOptionsExt;
#[cfg(feature = "cloud")]
use std::path::PathBuf;

#[cfg(feature = "feature-flags")]
use bevy_app::{App, Plugin, Startup};
#[cfg(feature = "feature-flags")]
use bevy_ecs::prelude::*;
#[cfg(feature = "feature-flags")]
use vmux_flag::Provider;
#[cfg(feature = "feature-flags")]
use vmux_flag::http::{AdminEndpoint, AdminEndpointSpec, Endpoint, LoopbackAdminEndpoint};
#[cfg(feature = "cloud")]
use zeroize::Zeroizing;

#[cfg(any(feature = "local", feature = "cloud"))]
use super::AccountPlatform;

#[cfg(any(feature = "local", feature = "cloud"))]
pub(crate) struct Platform;

#[cfg(any(feature = "local", feature = "cloud"))]
impl AccountPlatform for Platform {
    #[cfg(feature = "local")]
    fn apply_regular_read_flags(options: &mut OpenOptions) {
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }

    #[cfg(feature = "cloud")]
    fn supports_secure_credentials() -> bool {
        true
    }

    #[cfg(feature = "cloud")]
    fn load_existing_account_credential(
        data: PathBuf,
        scope: String,
    ) -> Result<Option<Zeroizing<Vec<u8>>>, String> {
        vmux_profile::account_credentials::AccountCredentials::at(data, scope)
            .load_existing()
            .map_err(|error| error.to_string())
    }

    #[cfg(feature = "cloud")]
    fn load_or_create_account_credential(
        data: PathBuf,
        scope: String,
        proposed: &[u8],
    ) -> Result<(Zeroizing<Vec<u8>>, bool), String> {
        vmux_profile::account_credentials::AccountCredentials::at(data, scope)
            .load_or_create(proposed)
            .map_err(|error| error.to_string())
    }
}

#[cfg(feature = "feature-flags")]
pub(crate) struct FeatureFlagsPlatformPlugin;

#[cfg(feature = "feature-flags")]
impl Plugin for FeatureFlagsPlatformPlugin {
    fn build(&self, app: &mut App) {
        if !app
            .world()
            .contains_resource::<crate::flags::ReleaseFlagsEnvConfig>()
        {
            app.insert_resource(crate::flags::ReleaseFlagsEnvConfig::from(
                crate::flags::ProcessReleaseFlagsEnv,
            ));
        }
        app.add_systems(Startup, configure_endpoints.after(crate::flags::Configured));
    }
}

#[cfg(feature = "feature-flags")]
fn configure_endpoints(
    env_config: Res<crate::flags::ReleaseFlagsEnvConfig>,
    mut commands: Commands,
    providers: Query<(Entity, &Name, Option<&Endpoint>), With<Provider>>,
) {
    let public = AdminEndpoint::try_from(AdminEndpointSpec {
        url: "https://api.vmux.ai/",
        environment: "production",
        credential: None,
    })
    .expect("static public endpoint");
    let snapshot =
        Endpoint::new("https://api.vmux.ai/v1/flags/snapshot").expect("static snapshot endpoint");
    let mut production = None;
    for (entity, name, endpoint) in &providers {
        if name.as_str() == "production" && endpoint == Some(&snapshot) {
            production = Some(entity);
            break;
        }
    }
    match production {
        Some(entity) => {
            commands.entity(entity).insert(public);
        }
        None => {
            commands.spawn((
                vmux_flag::ProviderBundle::new("production"),
                public,
                snapshot,
            ));
        }
    }
    if !matches!(vmux_profile::BUILD_PROFILE, "dev" | "local") {
        return;
    }
    let Some(url) = env_config.feature_admin_endpoint.as_deref() else {
        return;
    };
    let credential = env_config.feature_admin_token.clone();
    let environment = env_config
        .feature_admin_environment
        .clone()
        .unwrap_or_else(|| "development".into());
    let endpoint = match AdminEndpoint::try_from(AdminEndpointSpec {
        url,
        environment: &environment,
        credential,
    })
    .and_then(LoopbackAdminEndpoint::try_from)
    {
        Ok(LoopbackAdminEndpoint(endpoint)) if environment != "production" => endpoint,
        _ => {
            tracing::warn!("local flag administration endpoint rejected");
            return;
        }
    };
    let snapshot_url = format!("{}/v1/flags/snapshot", url.trim_end_matches('/'));
    let snapshot = match Endpoint::new(&snapshot_url) {
        Ok(endpoint) => endpoint,
        Err(_) => {
            tracing::warn!("local flag snapshot endpoint rejected");
            return;
        }
    };
    for (entity, name, existing) in &providers {
        if name.as_str() != environment {
            continue;
        }
        if existing != Some(&snapshot) {
            tracing::warn!("local flag administration differs from the release snapshot endpoint");
            return;
        }
        commands.entity(entity).insert(endpoint);
        return;
    }
    commands.spawn((
        vmux_flag::ProviderBundle::new(&environment),
        endpoint,
        snapshot,
    ));
}
