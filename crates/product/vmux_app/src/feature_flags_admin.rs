#[cfg(target_os = "macos")]
use bevy_app::Startup;
use bevy_app::{App, Plugin};
#[cfg(target_os = "macos")]
use bevy_ecs::prelude::*;
#[cfg(target_os = "macos")]
use vmux_feature::Provider;
#[cfg(target_os = "macos")]
use vmux_feature::http::Endpoint;

#[cfg(target_os = "macos")]
use crate::feature_flags::Configured;

pub(crate) struct FeatureFlagsPlugin;

impl Plugin for FeatureFlagsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(vmux_feature::registration::FeaturePagePlugin);
        #[cfg(target_os = "macos")]
        app.add_systems(Startup, configure_endpoints.after(Configured));
    }
}

#[cfg(target_os = "macos")]
fn configure_endpoints(
    mut commands: Commands,
    providers: Query<(Entity, &Name, Option<&Endpoint>), With<Provider>>,
) {
    let public =
        vmux_feature::registration::Endpoint::new("https://api.vmux.ai/", "production", None)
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
            commands.spawn((Provider::bundle("production"), public, snapshot));
        }
    }
    if !matches!(vmux_profile::BUILD_PROFILE, "dev" | "local") {
        return;
    }
    let Ok(url) = std::env::var("VMUX_FEATURE_ADMIN_ENDPOINT") else {
        return;
    };
    let credential = std::env::var("VMUX_FEATURE_ADMIN_TOKEN").ok();
    let environment =
        std::env::var("VMUX_FEATURE_ADMIN_ENVIRONMENT").unwrap_or_else(|_| "development".into());
    let endpoint = match vmux_feature::registration::Endpoint::new(&url, &environment, credential) {
        Ok(endpoint)
            if vmux_feature::registration::EndpointOps(&endpoint).is_loopback()
                && environment != "production" =>
        {
            endpoint
        }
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
    commands.spawn((Provider::bundle(&environment), endpoint, snapshot));
}
