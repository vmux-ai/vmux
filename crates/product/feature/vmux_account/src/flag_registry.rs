use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_flag::{
    CONTEXT_APP_VERSION, CONTEXT_BUILD_PROFILE, FlagContext, FlagDefinition, FlagIndex, FlagKey,
    FlagKind, FlagPlugin, FlagSet, FlagValue, RegisterFlagRequest,
};

#[cfg(any(feature = "cloud", feature = "release-flags"))]
use std::collections::BTreeSet;
#[cfg(any(feature = "cloud", feature = "release-flags"))]
use vmux_flag::{CONTEXT_ACCOUNT_ID, CONTEXT_INSTALLATION_ID, CONTEXT_OS, CONTEXT_PLAN};

#[cfg(feature = "cloud")]
use vmux_flag::{
    ClearLocalFlagOverrideRequest, CloudFlagRule, FlagCloudSnapshot, Flags,
    SetLocalFlagOverrideRequest,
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
pub(crate) struct BridgedFlag;

#[cfg(feature = "cloud")]
#[derive(Component)]
struct BridgedCloud;

#[cfg(feature = "cloud")]
#[derive(Component)]
struct BridgedLocal;

#[cfg(any(feature = "cloud", feature = "release-flags"))]
#[derive(Resource, Default)]
struct SyncedContextKeys(BTreeSet<String>);

pub(crate) struct FlagRegistryPlugin;

impl Plugin for FlagRegistryPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(FlagPlugin).add_systems(
            Update,
            (register_flags, seed_context).before(FlagSet::Register),
        );
        #[cfg(any(feature = "cloud", feature = "release-flags"))]
        app.init_resource::<SyncedContextKeys>()
            .configure_sets(Update, FlagSet::Register.after(vmux_feature::Set::Publish))
            .add_systems(
                Update,
                sync_installation_context
                    .in_set(ContextSync)
                    .after(vmux_feature::Set::Publish)
                    .before(FlagSet::Register)
                    .run_if(any_with_component::<vmux_feature::InstallationScope>),
            );
        #[cfg(feature = "cloud")]
        app.add_systems(
            Update,
            (
                bridge_release_flags.run_if(any_with_component::<BridgedFlag>),
                clear_failed_bridges.run_if(
                    any_with_component::<BridgedCloud>.or_else(any_with_component::<BridgedLocal>),
                ),
            )
                .chain()
                .after(vmux_feature::Set::Publish)
                .before(FlagSet::Register),
        )
        .add_systems(
            Update,
            sync_bridged_current
                .after(FlagSet::Evaluate)
                .before(crate::connection::Flow::Intent)
                .run_if(any_with_component::<BridgedFlag>),
        );
    }
}

fn register_flags(index: Res<FlagIndex>, mut register: MessageWriter<RegisterFlagRequest>) {
    let definitions = [
        FlagDefinition {
            key: FlagKey::from(ACCOUNT_CLOUD_FLAG),
            kind: FlagKind::Release,
            default: FlagValue::Bool(false),
            owner: "vmux".to_string(),
            description: "Enable Vmux cloud account authentication and connectivity".to_string(),
            requires: Vec::new(),
        },
        FlagDefinition {
            key: FlagKey::from(PROFILE_SYNC_FLAG),
            kind: FlagKind::Release,
            default: FlagValue::Bool(false),
            owner: "vmux".to_string(),
            description: "Enable cloud synchronization for local profiles".to_string(),
            requires: Vec::new(),
        },
    ];
    for definition in definitions {
        if !index.0.contains_key(definition.key.as_ref()) {
            register.write(RegisterFlagRequest::from(definition));
        }
    }
}

fn seed_context(mut context: ResMut<FlagContext>) {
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
    scopes: Query<
        &vmux_feature::flag::Context,
        (
            With<vmux_feature::InstallationScope>,
            Changed<vmux_feature::flag::Context>,
        ),
    >,
    mut flag_context: ResMut<FlagContext>,
    mut synced: ResMut<SyncedContextKeys>,
) {
    let Ok(context) = scopes.single() else {
        return;
    };
    let read_string =
        |attribute: vmux_feature::flag::Attribute| match context.attributes.get(&attribute) {
            Some(vmux_feature::flag::Value::String(value)) => Some(value.clone()),
            _ => None,
        };
    let installation = match context.subject.kind {
        vmux_feature::flag::SubjectKind::Installation => Some(context.subject.key.clone()),
        _ => read_string(vmux_feature::flag::Attribute::Installation),
    };
    let account = read_string(vmux_feature::flag::Attribute::Account).or_else(|| {
        (context.subject.kind == vmux_feature::flag::SubjectKind::Account)
            .then(|| context.subject.key.clone())
    });
    let workspace = read_string(vmux_feature::flag::Attribute::Workspace);
    let plan = read_string(vmux_feature::flag::Attribute::EntitlementTier);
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
        (CONTEXT_OS, vmux_feature::flag::Attribute::Platform),
        (
            CONTEXT_APP_VERSION,
            vmux_feature::flag::Attribute::AppVersion,
        ),
    ] {
        if let Some(value) = read_string(attribute)
            && flag_context.attributes.get(key) != Some(&value)
        {
            flag_context.attributes.insert(key.to_string(), value);
        }
    }
}

#[cfg(feature = "cloud")]
type ChangedBridgedFlags<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Name,
        &'static vmux_feature::flag::Decision<vmux_feature::flag::Value>,
        Has<BridgedCloud>,
        Has<BridgedLocal>,
    ),
    (
        With<BridgedFlag>,
        Changed<vmux_feature::flag::Decision<vmux_feature::flag::Value>>,
    ),
>;

#[cfg(feature = "cloud")]
fn bridge_release_flags(
    changed: ChangedBridgedFlags<'_, '_>,
    mut snapshot: ResMut<FlagCloudSnapshot>,
    mut set_local: MessageWriter<SetLocalFlagOverrideRequest>,
    mut clear_local: MessageWriter<ClearLocalFlagOverrideRequest>,
    mut commands: Commands,
) {
    for (entity, name, decision, had_cloud, had_local) in &changed {
        let key = name.as_str();
        let value = match &decision.value {
            vmux_feature::flag::Value::Boolean(flag) => FlagValue::Bool(*flag),
            vmux_feature::flag::Value::Integer(number) => FlagValue::Int(*number),
            vmux_feature::flag::Value::String(text) => FlagValue::String(text.clone()),
            vmux_feature::flag::Value::Float(_) | vmux_feature::flag::Value::Json(_) => continue,
        };
        match decision.details.source {
            vmux_feature::flag::Source::Cloud | vmux_feature::flag::Source::Cache => {
                if had_local {
                    clear_local.write(ClearLocalFlagOverrideRequest {
                        key: FlagKey::from(key),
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
            vmux_feature::flag::Source::Development => {
                set_local.write(SetLocalFlagOverrideRequest {
                    key: FlagKey::from(key),
                    value,
                });
                if !had_local {
                    commands.entity(entity).insert(BridgedLocal);
                }
            }
            vmux_feature::flag::Source::Default | vmux_feature::flag::Source::Retained => {
                if had_local {
                    clear_local.write(ClearLocalFlagOverrideRequest {
                        key: FlagKey::from(key),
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
type FailedBridgedFlags<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static Name, Has<BridgedCloud>, Has<BridgedLocal>),
    (
        With<BridgedFlag>,
        Without<vmux_feature::flag::Decision<vmux_feature::flag::Value>>,
        Or<(With<BridgedCloud>, With<BridgedLocal>)>,
    ),
>;

#[cfg(feature = "cloud")]
fn clear_failed_bridges(
    cleared: FailedBridgedFlags<'_, '_>,
    mut snapshot: ResMut<FlagCloudSnapshot>,
    mut clear_local: MessageWriter<ClearLocalFlagOverrideRequest>,
    mut commands: Commands,
) {
    for (entity, name, had_cloud, had_local) in &cleared {
        let key = name.as_str();
        if had_local {
            clear_local.write(ClearLocalFlagOverrideRequest {
                key: FlagKey::from(key),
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
    flags: Flags,
    mut bridged: Query<(&Name, &mut vmux_feature::Current), With<BridgedFlag>>,
) {
    for (name, mut current) in &mut bridged {
        let enabled = flags.enabled(name.as_str());
        if current.0 != enabled {
            current.0 = enabled;
        }
    }
}
