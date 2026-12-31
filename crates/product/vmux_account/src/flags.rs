#[cfg(feature = "feature-flags")]
pub use admin::FeatureFlagsPlugin;
use bevy_app::{App, Startup, Update};
use bevy_ecs::prelude::*;
use vmux_api::control::ControlCredentialSet;
use vmux_flag::cache as flag_cache;
use vmux_flag::clock::ClockPlugin;
use vmux_flag::flag::{Attribute, Context, ValidContext, Value};
use vmux_flag::http::{Credential, CredentialSource, Endpoint, HttpPlugin, RequireAuthorization};
use vmux_flag::{InstallationScope, ReleaseProvider, RuntimePlugin};
use vmux_path::EnvText;

#[cfg(feature = "feature-flags")]
mod admin;
mod identity;

#[derive(SystemSet, Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct Configured;

#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct ReleaseFlagsEnvConfig {
    pub flag_overrides_raw: Option<String>,
    pub release_flags_endpoint: Option<String>,
    pub release_flags_environment: Option<String>,
    pub feature_admin_endpoint: Option<String>,
    pub feature_admin_token: Option<String>,
    pub feature_admin_environment: Option<String>,
}

pub(crate) struct ProcessReleaseFlagsEnv;

impl From<ProcessReleaseFlagsEnv> for ReleaseFlagsEnvConfig {
    fn from(_: ProcessReleaseFlagsEnv) -> Self {
        Self {
            flag_overrides_raw: EnvText::from(vmux_flag::ENV_VAR).0,
            release_flags_endpoint: EnvText::from("VMUX_RELEASE_FLAGS_ENDPOINT").0,
            release_flags_environment: EnvText::from("VMUX_RELEASE_FLAGS_ENVIRONMENT").0,
            feature_admin_endpoint: EnvText::from("VMUX_FEATURE_ADMIN_ENDPOINT").0,
            feature_admin_token: EnvText::from("VMUX_FEATURE_ADMIN_TOKEN").0,
            feature_admin_environment: EnvText::from("VMUX_FEATURE_ADMIN_ENVIRONMENT").0,
        }
    }
}

pub struct ReleaseFlagsPlugin;

#[derive(Component, Default, Clone, Copy, PartialEq, Eq)]
pub enum WriterRole {
    #[default]
    Desktop,
    Daemon,
}

#[derive(Component)]
struct FlagCache;

impl bevy_app::Plugin for ReleaseFlagsPlugin {
    fn build(&self, app: &mut App) {
        if !app.world().contains_resource::<ReleaseFlagsEnvConfig>() {
            app.insert_resource(ReleaseFlagsEnvConfig::from(ProcessReleaseFlagsEnv));
        }
        app.add_plugins((
            RuntimePlugin,
            ClockPlugin,
            HttpPlugin,
            flag_cache::CachePlugin,
            identity::IdentityPlugin,
        ))
        .add_systems(Startup, configure_release.in_set(Configured))
        .add_systems(
            Update,
            bind_cache
                .after(vmux_flag::Set::Clock)
                .after(ControlCredentialSet)
                .before(flag_cache::Bind)
                .before(crate::flag_registry::ContextSync),
        );
        #[cfg(feature = "cloud")]
        app.add_systems(
            Update,
            bind_credentials
                .after(vmux_flag::Set::Clock)
                .before(vmux_flag::Set::Prepare),
        );
        let world = app.world_mut();
        if world.query::<&WriterRole>().iter(world).next().is_none() {
            world.spawn((Name::new("Flag writer role"), WriterRole::default()));
        }
    }

    fn finish(&self, app: &mut App) {
        if app.is_plugin_added::<vmux_flag::FlagPlugin>() {
            app.add_systems(Startup, load_env_overrides.after(Configured));
        }
    }
}

fn load_env_overrides(
    env_config: Res<ReleaseFlagsEnvConfig>,
    If(mut env_overrides): If<Single<&mut vmux_flag::EnvOverrides>>,
) {
    if let Some(raw) = env_config.flag_overrides_raw.as_deref()
        && let Ok(overrides) = vmux_flag::EnvOverrides::try_from(raw)
    {
        for (key, value) in overrides.0 {
            env_overrides.0.entry(key).or_insert(value);
        }
    }
}

fn configure_release(
    roles: Query<&WriterRole>,
    env_config: Res<ReleaseFlagsEnvConfig>,
    mut override_policies: Query<&mut vmux_flag::OverridePolicy>,
    mut commands: Commands,
) {
    let role = roles.single().copied().unwrap_or_default();
    if matches!(vmux_profile::BUILD_PROFILE, "dev" | "local")
        && let Ok(mut policy) = override_policies.single_mut()
    {
        *policy = vmux_flag::OverridePolicy::DEVELOPMENT;
    }
    let mut environment = "production".to_string();
    let mut endpoint = Endpoint::try_from("https://api.vmux.ai/v1/flags/snapshot").ok();
    if matches!(vmux_profile::BUILD_PROFILE, "dev" | "local")
        && let Some(url) = env_config.release_flags_endpoint.as_deref()
    {
        environment = env_config
            .release_flags_environment
            .clone()
            .unwrap_or_else(|| "development".into());
        endpoint = None;
        if url.starts_with("http://") {
            endpoint = Endpoint::try_from(url).ok();
        }
    }
    let provider = commands
        .spawn((
            vmux_flag::ProviderBundle::from(environment.as_str()),
            ReleaseProvider,
            RequireAuthorization,
        ))
        .id();
    if let Some(endpoint) = endpoint {
        commands.entity(provider).insert(endpoint);
    }
    commands.spawn((Name::new("Installation flags"), InstallationScope));
    let filename = match role {
        WriterRole::Desktop => "desktop.json",
        WriterRole::Daemon => "daemon.json",
    };
    let path = vmux_profile::Paths::current()
        .application_data()
        .join("flags")
        .join(filename);
    commands.spawn((
        Name::new("Feature cache"),
        FlagCache,
        flag_cache::Store,
        flag_cache::Location(path),
    ));
}

fn bind_cache(
    If(provider): If<
        Single<
            (
                Entity,
                &Name,
                Option<&Endpoint>,
                Option<&CredentialSource>,
                Option<&flag_cache::Binding>,
            ),
            With<ReleaseProvider>,
        >,
    >,
    If(store): If<Single<Entity, With<FlagCache>>>,
    If(scope): If<Single<(Entity, &Context), With<InstallationScope>>>,
    roles: Query<&WriterRole>,
    credentials: Query<&Credential>,
    #[cfg(feature = "cloud")] roots: Query<(Entity, &crate::Server), With<crate::Root>>,
    #[cfg(feature = "cloud")] accounts: Query<(&ChildOf, &crate::Binding), With<crate::Account>>,
    mut commands: Commands,
) {
    let (scope, context) = scope.into_inner();
    if ValidContext::try_from(context).is_err() {
        return;
    }
    let (provider, name, endpoint, source, existing) = provider.into_inner();
    let environment = name.as_str();
    let credential = source.and_then(|source| credentials.get(source.0).ok());
    let is_daemon = matches!(
        roles.single().copied().unwrap_or_default(),
        WriterRole::Daemon
    );
    let mut resolved = ("anonymous".to_string(), None, None);
    if is_daemon {
        if let (Some(credential), Some(endpoint)) = (credential, endpoint)
            && credential.as_ref().environment == environment
        {
            let account = credential.as_ref().account_id.to_string();
            let workspace = credential.as_ref().workspace_id.to_string();
            resolved = (
                format!("{}/{}/{}", endpoint.as_ref(), account, workspace),
                Some(account),
                Some(workspace),
            );
        }
    } else {
        #[cfg(feature = "cloud")]
        if let Ok((root, server)) = roots.single() {
            for (owner, binding) in &accounts {
                if owner.parent() != root || binding.server != server.to_string() {
                    continue;
                }
                let Some(account) = &binding.account_id else {
                    continue;
                };
                if !uuid::Uuid::parse_str(account).is_ok_and(|id| !id.is_nil()) {
                    continue;
                }
                let mut workspace = None;
                if let Some(credential) = credential
                    && credential.as_ref().account_id.to_string() == *account
                    && credential.as_ref().environment == environment
                {
                    workspace = Some(credential.as_ref().workspace_id.to_string());
                }
                resolved = (
                    format!("{}/{}", server, account),
                    Some(account.clone()),
                    workspace,
                );
                break;
            }
        }
    }
    let (identity, account, workspace) = resolved;
    let mut updated = context.clone();
    for (attribute, value) in [
        (Attribute::Account, account),
        (Attribute::Workspace, workspace),
    ] {
        match value {
            Some(value) => {
                updated.attributes.insert(attribute, Value::String(value));
            }
            None => {
                updated.attributes.remove(&attribute);
            }
        }
    }
    if updated.attributes != context.attributes {
        updated.generation = context.generation.saturating_add(1);
        commands.entity(scope).insert(updated);
    }
    let binding = flag_cache::Binding {
        store: *store,
        identity,
        installation: context.subject.key.clone(),
    };
    if existing != Some(&binding) {
        commands.entity(provider).insert(binding);
    }
}

#[cfg(feature = "cloud")]
fn bind_credentials(
    providers: Populated<(Entity, &Name, Option<&CredentialSource>), With<ReleaseProvider>>,
    If(root): If<Single<Entity, With<crate::Root>>>,
    brokers: Query<(Entity, &ChildOf, &crate::control::ControlBroker)>,
    mut commands: Commands,
) {
    let root = *root;
    for (provider, name, existing) in &providers {
        let mut selected = None;
        for (entity, owner, broker) in &brokers {
            if owner.parent() == root && broker.environment == name.as_str() {
                selected = Some(entity);
                break;
            }
        }
        let source = selected.unwrap_or_else(|| {
            commands
                .spawn((
                    Name::new("Feature authorization"),
                    crate::control::ControlBroker {
                        environment: name.as_str().into(),
                    },
                    ChildOf(root),
                ))
                .id()
        });
        if existing.is_none_or(|existing| existing.0 != source) {
            commands.entity(provider).insert(CredentialSource(source));
        }
    }
}

#[cfg(test)]
mod cache_context_tests {
    use super::*;
    use vmux_api::control::{ControlLease, ControlToken};
    use vmux_ecs::Revision;
    use vmux_test::TempDir;

    #[test]
    fn daemon_cache_context_tracks_its_own_credential_replacement_and_withdrawal() {
        let directory = TempDir::new("vmux-account-flags").unwrap();
        let mut app = App::new();
        app.world_mut()
            .spawn((Name::new("Flag writer role"), WriterRole::Daemon));
        app.add_plugins((vmux_job::JobsPlugin, ReleaseFlagsPlugin));
        app.update();
        let world = app.world_mut();
        let provider = world
            .query_filtered::<Entity, With<ReleaseProvider>>()
            .single(world)
            .unwrap();
        let scope = world
            .query_filtered::<Entity, With<InstallationScope>>()
            .single(world)
            .unwrap();
        let cache = world
            .query_filtered::<Entity, With<FlagCache>>()
            .single(world)
            .unwrap();
        world.entity_mut(scope).insert((
            identity::Location(directory.path().join("installation-id")),
            Context::from("10000000-0000-0000-0000-000000000001"),
        ));
        world
            .entity_mut(cache)
            .insert(flag_cache::Location(directory.path().join("daemon.json")));
        world.entity_mut(provider).remove::<Endpoint>();
        let endpoint = Endpoint::try_from("http://127.0.0.1:9/v1/flags/snapshot").unwrap();
        world.entity_mut(provider).insert(endpoint.clone());
        let account = uuid::Uuid::new_v4();
        let workspace = uuid::Uuid::new_v4();
        let source = world
            .spawn((
                Name::new("Accepted daemon credential"),
                Credential::try_from(ControlLease {
                    token: ControlToken::try_from("fixture-control-token".to_string()).unwrap(),
                    account_id: account,
                    device_id: uuid::Uuid::new_v4(),
                    workspace_id: workspace,
                    environment: "production".into(),
                    expires_at: u64::MAX,
                })
                .unwrap(),
                Revision(1),
            ))
            .id();
        world.entity_mut(provider).insert(CredentialSource(source));
        app.update();
        let context = app.world().get::<Context>(scope).unwrap();
        assert_eq!(
            context.attributes.get(&Attribute::Account),
            Some(&Value::String(account.to_string()))
        );
        assert_eq!(
            context.attributes.get(&Attribute::Workspace),
            Some(&Value::String(workspace.to_string()))
        );
        let first = app
            .world()
            .get::<flag_cache::Binding>(provider)
            .unwrap()
            .identity
            .clone();
        let replacement = uuid::Uuid::new_v4();
        app.world_mut().entity_mut(source).insert((
            Credential::try_from(ControlLease {
                token: ControlToken::try_from("replacement-control-token".to_string()).unwrap(),
                account_id: replacement,
                device_id: uuid::Uuid::new_v4(),
                workspace_id: workspace,
                environment: "production".into(),
                expires_at: u64::MAX,
            })
            .unwrap(),
            Revision(2),
        ));
        app.update();
        let context = app.world().get::<Context>(scope).unwrap();
        assert_eq!(
            context.attributes.get(&Attribute::Account),
            Some(&Value::String(replacement.to_string()))
        );
        assert_ne!(
            app.world()
                .get::<flag_cache::Binding>(provider)
                .unwrap()
                .identity,
            first
        );
        app.world_mut().entity_mut(source).remove::<Credential>();
        app.update();
        let context = app.world().get::<Context>(scope).unwrap();
        assert!(!context.attributes.contains_key(&Attribute::Account));
        assert!(!context.attributes.contains_key(&Attribute::Workspace));
        assert_eq!(
            app.world()
                .get::<flag_cache::Binding>(provider)
                .unwrap()
                .identity,
            "anonymous"
        );
    }
}
