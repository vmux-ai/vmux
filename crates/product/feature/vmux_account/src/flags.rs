#[cfg(feature = "feature-flags")]
pub use admin::FeatureFlagsPlugin;
use bevy_app::{App, Startup, Update};
use bevy_ecs::prelude::*;
use vmux_flag::http::{Endpoint, HttpPlugin};
use vmux_flag::{InstallationScope, ReleaseProvider, RuntimePlugin};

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
        let mut config = Self::default();
        for (key, value) in std::env::vars() {
            if key == vmux_flag::ENV_VAR {
                config.flag_overrides_raw = Some(value);
            } else {
                match key.as_str() {
                    "VMUX_RELEASE_FLAGS_ENDPOINT" => config.release_flags_endpoint = Some(value),
                    "VMUX_RELEASE_FLAGS_ENVIRONMENT" => {
                        config.release_flags_environment = Some(value);
                    }
                    "VMUX_FEATURE_ADMIN_ENDPOINT" => config.feature_admin_endpoint = Some(value),
                    "VMUX_FEATURE_ADMIN_TOKEN" => config.feature_admin_token = Some(value),
                    "VMUX_FEATURE_ADMIN_ENVIRONMENT" => {
                        config.feature_admin_environment = Some(value);
                    }
                    _ => {}
                }
            }
        }
        config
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
            vmux_flag::clock::ClockPlugin,
            HttpPlugin,
            vmux_flag::cache::CachePlugin,
            identity::IdentityPlugin,
        ))
        .add_systems(Startup, configure_release.in_set(Configured))
        .add_systems(
            Update,
            bind_cache
                .after(vmux_flag::Set::Clock)
                .after(vmux_api::control::ControlCredentialSet)
                .before(vmux_flag::cache::Bind)
                .before(crate::flag_registry::ContextSync)
                .run_if(any_with_component::<FlagCache>)
                .run_if(any_with_component::<vmux_flag::flag::Context>),
        );
        #[cfg(feature = "cloud")]
        app.add_systems(
            Update,
            bind_credentials
                .after(vmux_flag::Set::Clock)
                .before(vmux_flag::Set::Prepare)
                .run_if(any_with_component::<crate::Root>)
                .run_if(any_with_component::<ReleaseProvider>),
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
    mut env_overrides: Query<&mut vmux_flag::FlagEnvOverrides>,
) {
    let Ok(mut env_overrides) = env_overrides.single_mut() else {
        return;
    };
    if let Some(raw) = env_config.flag_overrides_raw.as_deref()
        && let Ok(overrides) = vmux_flag::FlagEnvOverrides::try_from(raw)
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
        *policy = vmux_flag::OverridePolicy::development();
    }
    let mut environment = "production".to_string();
    let mut endpoint = Some(
        Endpoint::new("https://api.vmux.ai/v1/flags/snapshot").expect("compiled release endpoint"),
    );
    if matches!(vmux_profile::BUILD_PROFILE, "dev" | "local")
        && let Some(url) = env_config.release_flags_endpoint.as_deref()
    {
        environment = env_config
            .release_flags_environment
            .clone()
            .unwrap_or_else(|| "development".into());
        endpoint = None;
        if url.starts_with("http://") {
            endpoint = Endpoint::new(url).ok();
        }
    }
    let provider = commands
        .spawn((
            vmux_flag::ProviderBundle::new(&environment),
            ReleaseProvider,
            vmux_flag::http::RequireAuthorization,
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
    let path = vmux_profile::ProfilePaths::current()
        .application_data()
        .join("flags")
        .join(filename);
    commands.spawn((
        Name::new("Feature cache"),
        FlagCache,
        vmux_flag::cache::Store,
        vmux_flag::cache::Location(path),
    ));
}

#[derive(bevy_ecs::system::SystemParam)]
struct CacheContext<'w, 's> {
    roles: Query<'w, 's, &'static WriterRole>,
    credentials: Query<'w, 's, &'static vmux_flag::http::Credential>,
    #[cfg(feature = "cloud")]
    roots: Query<'w, 's, (Entity, &'static crate::Server), With<crate::Root>>,
    #[cfg(feature = "cloud")]
    accounts: Query<'w, 's, (&'static ChildOf, &'static crate::Binding), With<crate::Account>>,
}

impl CacheContext<'_, '_> {
    fn current(
        &self,
        environment: &str,
        endpoint: Option<&Endpoint>,
        source: Option<&vmux_flag::http::CredentialSource>,
    ) -> (String, Option<String>, Option<String>) {
        let credential = source.and_then(|source| self.credentials.get(source.0).ok());
        let is_daemon = matches!(
            self.roles.single().copied().unwrap_or_default(),
            WriterRole::Daemon
        );
        if is_daemon {
            let Some(credential) = credential else {
                return ("anonymous".into(), None, None);
            };
            if credential.as_ref().environment != environment {
                return ("anonymous".into(), None, None);
            }
            let Some(endpoint) = endpoint else {
                return ("anonymous".into(), None, None);
            };
            let account = credential.as_ref().account_id.to_string();
            let workspace = credential.as_ref().workspace_id.to_string();
            return (
                format!("{}/{}/{}", endpoint.as_ref(), account, workspace),
                Some(account),
                Some(workspace),
            );
        }
        #[cfg(feature = "cloud")]
        if let Ok((root, server)) = self.roots.single() {
            for (owner, binding) in &self.accounts {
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
                return (
                    format!("{}/{}", server, account),
                    Some(account.clone()),
                    workspace,
                );
            }
        }
        ("anonymous".into(), None, None)
    }
}

fn bind_cache(
    providers: Query<
        (
            Entity,
            &Name,
            Option<&Endpoint>,
            Option<&vmux_flag::http::CredentialSource>,
            Option<&vmux_flag::cache::Binding>,
        ),
        With<ReleaseProvider>,
    >,
    stores: Query<Entity, With<FlagCache>>,
    scopes: Query<(Entity, &vmux_flag::flag::Context), With<InstallationScope>>,
    identity: CacheContext,
    mut commands: Commands,
) {
    let Ok(store) = stores.single() else {
        return;
    };
    let Ok((scope, context)) = scopes.single() else {
        return;
    };
    if vmux_flag::flag::ValidContext::try_from(context).is_err() {
        return;
    }
    let Ok((provider, name, endpoint, source, existing)) = providers.single() else {
        return;
    };
    let (identity, account, workspace) = identity.current(name.as_str(), endpoint, source);
    let mut updated = context.clone();
    for (attribute, value) in [
        (vmux_flag::flag::Attribute::Account, account),
        (vmux_flag::flag::Attribute::Workspace, workspace),
    ] {
        match value {
            Some(value) => {
                updated
                    .attributes
                    .insert(attribute, vmux_flag::flag::Value::String(value));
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
    let binding = vmux_flag::cache::Binding {
        store,
        identity,
        installation: context.subject.key.clone(),
    };
    if existing != Some(&binding) {
        commands.entity(provider).insert(binding);
    }
}

#[cfg(feature = "cloud")]
fn bind_credentials(
    providers: Query<
        (Entity, &Name, Option<&vmux_flag::http::CredentialSource>),
        With<ReleaseProvider>,
    >,
    roots: Query<Entity, With<crate::Root>>,
    brokers: Query<(Entity, &ChildOf, &crate::control::ControlBroker)>,
    mut commands: Commands,
) {
    let Ok(root) = roots.single() else {
        return;
    };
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
            commands
                .entity(provider)
                .insert(vmux_flag::http::CredentialSource(source));
        }
    }
}

#[cfg(test)]
mod cache_context_tests {
    use super::*;
    use vmux_ecs::Revision;
    use vmux_flag::flag::{Attribute, Context, Value};
    use vmux_flag::http::{Credential, CredentialSource};
    use vmux_test::TestTempDir;

    #[test]
    fn daemon_cache_context_tracks_its_own_credential_replacement_and_withdrawal() {
        let directory = TestTempDir::new("vmux-account-flags").unwrap();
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
            Context::installation("10000000-0000-0000-0000-000000000001"),
        ));
        world.entity_mut(cache).insert(vmux_flag::cache::Location(
            directory.path().join("daemon.json"),
        ));
        world.entity_mut(provider).remove::<Endpoint>();
        let endpoint = Endpoint::new("http://127.0.0.1:9/v1/flags/snapshot").unwrap();
        world.entity_mut(provider).insert(endpoint.clone());
        let account = uuid::Uuid::new_v4();
        let workspace = uuid::Uuid::new_v4();
        let source = world
            .spawn((
                Name::new("Accepted daemon credential"),
                Credential::new(
                    "fixture-control-token".into(),
                    account,
                    uuid::Uuid::new_v4(),
                    workspace,
                    "production".into(),
                    u64::MAX,
                )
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
            .get::<vmux_flag::cache::Binding>(provider)
            .unwrap()
            .identity
            .clone();
        let replacement = uuid::Uuid::new_v4();
        app.world_mut().entity_mut(source).insert((
            Credential::new(
                "replacement-control-token".into(),
                replacement,
                uuid::Uuid::new_v4(),
                workspace,
                "production".into(),
                u64::MAX,
            )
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
                .get::<vmux_flag::cache::Binding>(provider)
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
                .get::<vmux_flag::cache::Binding>(provider)
                .unwrap()
                .identity,
            "anonymous"
        );
    }
}
