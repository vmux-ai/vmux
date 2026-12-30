use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_flag::{CONTEXT_APP_VERSION, CONTEXT_BUILD_PROFILE, Context, FlagPlugin, FlagSet};

#[cfg(any(feature = "cloud", feature = "release-flags"))]
use std::collections::BTreeSet;
#[cfg(any(feature = "cloud", feature = "release-flags"))]
use vmux_flag::flag;
#[cfg(any(feature = "cloud", feature = "release-flags"))]
use vmux_flag::{CONTEXT_ACCOUNT_ID, CONTEXT_INSTALLATION_ID, CONTEXT_OS, CONTEXT_PLAN};

#[cfg(feature = "cloud")]
use vmux_flag::{
    ClearLocalFlagOverrideRequest, CloudFlagRule, CloudSnapshot, Index, Key,
    SetLocalFlagOverrideRequest, State, Value,
};

pub const ACCOUNT_CLOUD_FLAG: &str = "account.cloud";
pub const PROFILE_SYNC_FLAG: &str = "profile.sync";

#[cfg(any(feature = "cloud", feature = "release-flags"))]
pub(crate) const CONTEXT_WORKSPACE_ID: &str = "workspace_id";

#[cfg(any(feature = "cloud", feature = "release-flags"))]
#[vmux_ecs::system_set]
pub(crate) struct ContextSync;

#[cfg(feature = "cloud")]
#[derive(Component)]
pub(crate) struct BridgedToggle;

#[cfg(feature = "cloud")]
#[derive(Component)]
struct BridgedCloud;

#[cfg(feature = "cloud")]
#[derive(Component)]
struct BridgedLocal;

#[cfg(any(feature = "cloud", feature = "release-flags"))]
#[derive(Component, Default)]
struct SyncedContextKeys(BTreeSet<String>);

pub(crate) struct FlagRegistryPlugin;

impl Plugin for FlagRegistryPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((FlagPlugin, vmux_flag::ManifestFlagGatePlugin))
            .add_systems(Update, seed_context.before(FlagSet::Register));
        #[cfg(any(feature = "cloud", feature = "release-flags"))]
        {
            app.configure_sets(Update, FlagSet::Register.after(vmux_flag::Set::Publish))
                .add_systems(
                    Update,
                    sync_installation_context
                        .in_set(ContextSync)
                        .after(vmux_flag::Set::Publish)
                        .before(FlagSet::Register),
                );
            let world = app.world_mut();
            if world
                .query::<&SyncedContextKeys>()
                .iter(world)
                .next()
                .is_none()
            {
                world.spawn((
                    Name::new("Synced flag context keys"),
                    SyncedContextKeys::default(),
                ));
            }
        }
        #[cfg(feature = "cloud")]
        app.add_systems(
            Update,
            (bridge_release_flags, clear_failed_bridges)
                .chain()
                .after(vmux_flag::Set::Publish)
                .before(FlagSet::Register),
        )
        .add_systems(
            Update,
            sync_bridged_current
                .after(FlagSet::Evaluate)
                .before(crate::connection::Flow::Intent),
        );
    }
}

fn seed_context(If(mut context): If<Single<&mut Context>>) {
    if !context.attributes.contains_key(CONTEXT_APP_VERSION) {
        context.attributes.insert(
            CONTEXT_APP_VERSION.to_string(),
            env!("CARGO_PKG_VERSION").to_string(),
        );
    }
    if !context.attributes.contains_key(CONTEXT_BUILD_PROFILE) {
        context.attributes.insert(
            CONTEXT_BUILD_PROFILE.to_string(),
            vmux_profile::BUILD_PROFILE.to_string(),
        );
    }
}

#[cfg(any(feature = "cloud", feature = "release-flags"))]
fn sync_installation_context(
    If(context): If<
        Single<&flag::Context, (With<vmux_flag::InstallationScope>, Changed<flag::Context>)>,
    >,
    If(mut flag_context): If<Single<&mut Context>>,
    If(mut synced): If<Single<&mut SyncedContextKeys>>,
) {
    let read_string = |attribute: flag::Attribute| match context.attributes.get(&attribute) {
        Some(flag::Value::String(value)) => Some(value.clone()),
        _ => None,
    };
    let installation = match context.subject.kind {
        flag::SubjectKind::Installation => Some(context.subject.key.clone()),
        _ => read_string(flag::Attribute::Installation),
    };
    let account = read_string(flag::Attribute::Account).or_else(|| {
        (context.subject.kind == flag::SubjectKind::Account).then(|| context.subject.key.clone())
    });
    let workspace = read_string(flag::Attribute::Workspace);
    let plan = read_string(flag::Attribute::EntitlementTier);
    for (key, next) in [
        (CONTEXT_INSTALLATION_ID, installation),
        (CONTEXT_ACCOUNT_ID, account),
        (CONTEXT_WORKSPACE_ID, workspace),
        (CONTEXT_PLAN, plan),
    ] {
        match next {
            Some(value) => {
                if flag_context.attributes.get(key) != Some(&value) {
                    flag_context.attributes.insert(key.to_string(), value);
                }
                synced.0.insert(key.to_string());
            }
            None => {
                if synced.0.remove(key) && flag_context.attributes.contains_key(key) {
                    flag_context.attributes.remove(key);
                }
            }
        }
    }
    for (key, attribute) in [
        (CONTEXT_OS, flag::Attribute::Platform),
        (CONTEXT_APP_VERSION, flag::Attribute::AppVersion),
    ] {
        if let Some(value) = read_string(attribute)
            && flag_context.attributes.get(key) != Some(&value)
        {
            flag_context.attributes.insert(key.to_string(), value);
        }
    }
}

#[cfg(feature = "cloud")]
fn bridge_release_flags(
    changed: Populated<
        '_,
        '_,
        (
            Entity,
            &'static Name,
            &'static flag::Decision<flag::Value>,
            Has<BridgedCloud>,
            Has<BridgedLocal>,
        ),
        (With<BridgedToggle>, Changed<flag::Decision<flag::Value>>),
    >,
    If(mut snapshot): If<Single<&mut CloudSnapshot>>,
    mut set_local: MessageWriter<SetLocalFlagOverrideRequest>,
    mut clear_local: MessageWriter<ClearLocalFlagOverrideRequest>,
    mut commands: Commands,
) {
    for (entity, name, decision, had_cloud, had_local) in &changed {
        let key = name.as_str();
        let Ok(value) = Value::try_from(&decision.value) else {
            continue;
        };
        match decision.details.source {
            flag::Source::Cloud | flag::Source::Cache => {
                if had_local {
                    clear_local.write(ClearLocalFlagOverrideRequest {
                        key: Key::from(key),
                    });
                    commands.entity(entity).remove::<BridgedLocal>();
                }
                let rule = CloudFlagRule {
                    default_value: Some(value),
                    default_variant: decision.details.variant.clone(),
                    targeting: Vec::new(),
                    rollout: None,
                };
                if snapshot.rules.get(key) != Some(&rule) {
                    snapshot.rules.insert(key.to_string(), rule);
                    snapshot.revision = snapshot.revision.saturating_add(1);
                }
                if !had_cloud {
                    commands.entity(entity).insert(BridgedCloud);
                }
            }
            flag::Source::Development => {
                set_local.write(SetLocalFlagOverrideRequest {
                    key: Key::from(key),
                    value,
                });
                if !had_local {
                    commands.entity(entity).insert(BridgedLocal);
                }
            }
            flag::Source::Default | flag::Source::Retained => {
                if had_local {
                    clear_local.write(ClearLocalFlagOverrideRequest {
                        key: Key::from(key),
                    });
                    commands.entity(entity).remove::<BridgedLocal>();
                }
                if had_cloud {
                    if snapshot.rules.remove(key).is_some() {
                        snapshot.revision = snapshot.revision.saturating_add(1);
                    }
                    commands.entity(entity).remove::<BridgedCloud>();
                }
            }
        }
    }
}

#[cfg(feature = "cloud")]
fn clear_failed_bridges(
    cleared: Populated<
        '_,
        '_,
        (Entity, &'static Name, Has<BridgedCloud>, Has<BridgedLocal>),
        (
            With<BridgedToggle>,
            Without<flag::Decision<flag::Value>>,
            Or<(With<BridgedCloud>, With<BridgedLocal>)>,
        ),
    >,
    If(mut snapshot): If<Single<&mut CloudSnapshot>>,
    mut clear_local: MessageWriter<ClearLocalFlagOverrideRequest>,
    mut commands: Commands,
) {
    for (entity, name, had_cloud, had_local) in &cleared {
        let key = name.as_str();
        if had_local {
            clear_local.write(ClearLocalFlagOverrideRequest {
                key: Key::from(key),
            });
            commands.entity(entity).remove::<BridgedLocal>();
        }
        if had_cloud {
            if snapshot.rules.remove(key).is_some() {
                snapshot.revision = snapshot.revision.saturating_add(1);
            }
            commands.entity(entity).remove::<BridgedCloud>();
        }
    }
}

#[cfg(feature = "cloud")]
fn sync_bridged_current(
    index: Option<Res<Index>>,
    states: Query<&State>,
    mut bridged: Populated<(&Name, &mut vmux_flag::Current), With<BridgedToggle>>,
) {
    for (name, mut current) in &mut bridged {
        let enabled = index
            .as_deref()
            .and_then(|index| index.0.get(name.as_str()).copied())
            .and_then(|entity| states.get(entity).ok())
            .is_some_and(|state| state.enabled);
        if current.0 != enabled {
            current.0 = enabled;
        }
    }
}
