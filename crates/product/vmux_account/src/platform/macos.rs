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
use vmux_profile::account_credentials::{AccountCredentials, LoadedAccountCredentials};
#[cfg(feature = "cloud")]
use zeroize::Zeroizing;

#[cfg(feature = "local")]
use super::RegularReadFlags;
#[cfg(feature = "cloud")]
use super::{AccountCredentialMaterial, ExistingAccountCredential};

#[cfg(feature = "cloud")]
pub(crate) const SUPPORTS_SECURE_CREDENTIALS: bool = true;

#[cfg(feature = "local")]
impl From<&mut OpenOptions> for RegularReadFlags {
    fn from(options: &mut OpenOptions) -> Self {
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        Self(())
    }
}

#[cfg(feature = "cloud")]
impl TryFrom<(PathBuf, String)> for ExistingAccountCredential {
    type Error = String;

    fn try_from((data, scope): (PathBuf, String)) -> Result<Self, String> {
        let credentials = AccountCredentials::from((data, scope));
        Option::<Zeroizing<Vec<u8>>>::try_from(&credentials)
            .map(Self)
            .map_err(|error| error.to_string())
    }
}

#[cfg(feature = "cloud")]
impl TryFrom<(PathBuf, String, &[u8])> for AccountCredentialMaterial {
    type Error = String;

    fn try_from((data, scope, proposed): (PathBuf, String, &[u8])) -> Result<Self, String> {
        let credentials = AccountCredentials::from((data, scope));
        LoadedAccountCredentials::try_from((&credentials, proposed))
            .map(|loaded| Self((loaded.bytes, loaded.existed)))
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
    let Ok(public) = AdminEndpoint::try_from(AdminEndpointSpec {
        url: "https://api.vmux.ai/",
        environment: "production",
        credential: None,
    }) else {
        tracing::error!("static public flag administration endpoint rejected");
        return;
    };
    let Ok(snapshot) = Endpoint::try_from("https://api.vmux.ai/v1/flags/snapshot") else {
        tracing::error!("static public flag snapshot endpoint rejected");
        return;
    };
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
                vmux_flag::ProviderBundle::from("production"),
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
    let snapshot = match Endpoint::try_from(snapshot_url.as_str()) {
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
        vmux_flag::ProviderBundle::from(environment.as_str()),
        endpoint,
        snapshot,
    ));
}
