use std::collections::BTreeMap;

use bevy_app::App;
use bevy_ecs::prelude::*;
use bevy_ecs::system::RunSystemOnce;
use vmux_account::{ACCOUNT_CLOUD_FLAG, AccountPlugin, PROFILE_SYNC_FLAG};
use vmux_flag::{
    ApplyFlagSnapshotRequest, AttributeCondition, CONTEXT_ACCOUNT_ID, CONTEXT_APP_VERSION,
    CONTEXT_BUILD_PROFILE, CONTEXT_INSTALLATION_ID, CONTEXT_PLAN, ClearLocalFlagOverrideRequest,
    CloudFlagRule, FlagChanged, FlagCloudSnapshot, FlagContext, FlagEnvOverrides, FlagKey,
    FlagSource, FlagValue, Flags, MatchOperator, RolloutRule, SetLocalFlagOverrideRequest,
    TargetingRule,
};

#[derive(Resource, Default)]
struct ObservedFlagChanges(Vec<FlagChanged>);

fn observe_flag_change(trigger: On<FlagChanged>, mut log: ResMut<ObservedFlagChanges>) {
    log.0.push(trigger.event().clone());
}

fn read_flag(app: &mut App, key: &str) -> (bool, Option<FlagSource>, Option<String>) {
    let target = key.to_string();
    app.world_mut()
        .run_system_once(move |flags: Flags| {
            (
                flags.enabled(&target),
                flags.source(&target),
                flags.variant(&target).map(str::to_string),
            )
        })
        .expect("read account flag from vmux_flag")
}

#[test]
fn account_flags_register_and_follow_env_over_local_over_cloud_over_default_precedence() {
    let mut app = App::new();
    app.init_resource::<ObservedFlagChanges>()
        .add_plugins(AccountPlugin::core())
        .add_observer(observe_flag_change);
    app.update();

    assert_eq!(
        read_flag(&mut app, ACCOUNT_CLOUD_FLAG),
        (false, Some(FlagSource::Default), None)
    );
    assert_eq!(
        read_flag(&mut app, PROFILE_SYNC_FLAG),
        (false, Some(FlagSource::Default), None)
    );

    let definitions: BTreeMap<String, (vmux_flag::FlagKind, String, String)> = app
        .world_mut()
        .query::<&vmux_flag::FlagDefinition>()
        .iter(app.world())
        .map(|def| {
            (
                def.key.0.clone(),
                (def.kind, def.owner.clone(), def.description.clone()),
            )
        })
        .collect();
    assert_eq!(
        definitions.get(ACCOUNT_CLOUD_FLAG),
        Some(&(
            vmux_flag::FlagKind::Release,
            "vmux".to_string(),
            "Enable Vmux cloud account authentication and connectivity".to_string(),
        ))
    );
    assert_eq!(
        definitions.get(PROFILE_SYNC_FLAG),
        Some(&(
            vmux_flag::FlagKind::Release,
            "vmux".to_string(),
            "Enable cloud synchronization for local profiles".to_string(),
        ))
    );

    let world = app.world_mut();
    let context = world.query::<&FlagContext>().single(world).unwrap().clone();
    assert!(context.attributes.contains_key(CONTEXT_APP_VERSION));
    assert!(context.attributes.contains_key(CONTEXT_BUILD_PROFILE));

    app.world_mut()
        .write_message(ApplyFlagSnapshotRequest::from(FlagCloudSnapshot {
            revision: 1,
            rules: BTreeMap::from([
                (
                    ACCOUNT_CLOUD_FLAG.to_string(),
                    CloudFlagRule {
                        default_value: Some(FlagValue::Bool(true)),
                        default_variant: Some("cloud-ga".to_string()),
                        targeting: Vec::new(),
                        rollout: None,
                    },
                ),
                (
                    PROFILE_SYNC_FLAG.to_string(),
                    CloudFlagRule {
                        default_value: Some(FlagValue::Bool(true)),
                        default_variant: Some("sync-v1".to_string()),
                        targeting: Vec::new(),
                        rollout: None,
                    },
                ),
            ]),
        }));
    app.update();

    assert_eq!(
        read_flag(&mut app, ACCOUNT_CLOUD_FLAG),
        (true, Some(FlagSource::Cloud), Some("cloud-ga".to_string()))
    );
    assert_eq!(
        read_flag(&mut app, PROFILE_SYNC_FLAG),
        (true, Some(FlagSource::Cloud), Some("sync-v1".to_string()))
    );

    app.world_mut().write_message(SetLocalFlagOverrideRequest {
        key: FlagKey::from(ACCOUNT_CLOUD_FLAG),
        value: FlagValue::Bool(false),
    });
    app.update();

    assert_eq!(
        read_flag(&mut app, ACCOUNT_CLOUD_FLAG),
        (false, Some(FlagSource::Local), None)
    );
    assert_eq!(
        read_flag(&mut app, PROFILE_SYNC_FLAG),
        (true, Some(FlagSource::Cloud), Some("sync-v1".to_string()))
    );

    let env_overrides = FlagEnvOverrides::try_from("account.cloud=true,profile.sync=0")
        .expect("parse account env overrides");
    let world = app.world_mut();
    *world
        .query::<&mut FlagEnvOverrides>()
        .single_mut(world)
        .unwrap() = env_overrides;
    app.update();

    assert_eq!(
        read_flag(&mut app, ACCOUNT_CLOUD_FLAG),
        (true, Some(FlagSource::Env), None)
    );
    assert_eq!(
        read_flag(&mut app, PROFILE_SYNC_FLAG),
        (false, Some(FlagSource::Env), None)
    );

    let world = app.world_mut();
    world
        .query::<&mut FlagEnvOverrides>()
        .single_mut(world)
        .unwrap()
        .0
        .clear();
    app.update();

    assert_eq!(
        read_flag(&mut app, ACCOUNT_CLOUD_FLAG),
        (false, Some(FlagSource::Local), None)
    );
    assert_eq!(
        read_flag(&mut app, PROFILE_SYNC_FLAG),
        (true, Some(FlagSource::Cloud), Some("sync-v1".to_string()))
    );

    app.world_mut()
        .write_message(ClearLocalFlagOverrideRequest {
            key: FlagKey::from(ACCOUNT_CLOUD_FLAG),
        });
    app.update();

    assert_eq!(
        read_flag(&mut app, ACCOUNT_CLOUD_FLAG),
        (true, Some(FlagSource::Cloud), Some("cloud-ga".to_string()))
    );

    let observed = &app.world().resource::<ObservedFlagChanges>().0;
    let account_transitions: Vec<(FlagValue, FlagSource)> = observed
        .iter()
        .filter(|change| change.key.as_ref() == ACCOUNT_CLOUD_FLAG)
        .map(|change| (change.current.clone(), change.source))
        .collect();
    assert_eq!(
        account_transitions,
        vec![
            (FlagValue::Bool(true), FlagSource::Cloud),
            (FlagValue::Bool(false), FlagSource::Local),
            (FlagValue::Bool(true), FlagSource::Env),
            (FlagValue::Bool(false), FlagSource::Local),
            (FlagValue::Bool(true), FlagSource::Cloud),
        ]
    );
}

#[test]
fn account_cloud_targeting_and_identity_bucketing_recompute_reactively() {
    let mut app = App::new();
    app.add_plugins(AccountPlugin::core());
    app.update();

    app.world_mut()
        .write_message(ApplyFlagSnapshotRequest::from(FlagCloudSnapshot {
            revision: 1,
            rules: BTreeMap::from([(
                ACCOUNT_CLOUD_FLAG.to_string(),
                CloudFlagRule {
                    default_value: Some(FlagValue::Bool(false)),
                    default_variant: Some("control".to_string()),
                    targeting: vec![TargetingRule {
                        conditions: vec![
                            AttributeCondition {
                                attribute: CONTEXT_PLAN.to_string(),
                                operator: MatchOperator::Equals,
                                values: vec!["pro".to_string()],
                            },
                            AttributeCondition {
                                attribute: CONTEXT_ACCOUNT_ID.to_string(),
                                operator: MatchOperator::StartsWith,
                                values: vec!["acct-".to_string()],
                            },
                        ],
                        value: FlagValue::Bool(true),
                        variant: Some("pro-cloud".to_string()),
                        rollout: None,
                    }],
                    rollout: Some(RolloutRule {
                        percentage: 25,
                        bucket_by: String::new(),
                        salt: "account-cloud-2026".to_string(),
                        value: FlagValue::Bool(true),
                        variant: Some("rollout-25".to_string()),
                    }),
                },
            )]),
        }));
    app.update();

    let mut bucket_25 = Vec::new();
    for idx in 0..200 {
        let installation = format!("install-{idx}");
        {
            let world = app.world_mut();
            let mut ctx = world.query::<&mut FlagContext>().single_mut(world).unwrap();
            ctx.attributes.remove(CONTEXT_PLAN);
            ctx.attributes.remove(CONTEXT_ACCOUNT_ID);
            ctx.attributes
                .insert(CONTEXT_INSTALLATION_ID.to_string(), installation.clone());
        }
        app.update();
        let (first, source, _) = read_flag(&mut app, ACCOUNT_CLOUD_FLAG);
        assert_eq!(source, Some(FlagSource::Cloud));
        app.update();
        let (second, _, _) = read_flag(&mut app, ACCOUNT_CLOUD_FLAG);
        assert_eq!(first, second);
        if first {
            bucket_25.push(installation);
        }
    }
    assert!(!bucket_25.is_empty());
    assert!(bucket_25.len() < 200);

    app.world_mut()
        .write_message(ApplyFlagSnapshotRequest::from(FlagCloudSnapshot {
            revision: 2,
            rules: BTreeMap::from([(
                ACCOUNT_CLOUD_FLAG.to_string(),
                CloudFlagRule {
                    default_value: Some(FlagValue::Bool(false)),
                    default_variant: Some("control".to_string()),
                    targeting: vec![TargetingRule {
                        conditions: vec![
                            AttributeCondition {
                                attribute: CONTEXT_PLAN.to_string(),
                                operator: MatchOperator::Equals,
                                values: vec!["pro".to_string()],
                            },
                            AttributeCondition {
                                attribute: CONTEXT_ACCOUNT_ID.to_string(),
                                operator: MatchOperator::StartsWith,
                                values: vec!["acct-".to_string()],
                            },
                        ],
                        value: FlagValue::Bool(true),
                        variant: Some("pro-cloud".to_string()),
                        rollout: None,
                    }],
                    rollout: Some(RolloutRule {
                        percentage: 50,
                        bucket_by: String::new(),
                        salt: "account-cloud-2026".to_string(),
                        value: FlagValue::Bool(true),
                        variant: Some("rollout-50".to_string()),
                    }),
                },
            )]),
        }));
    for installation in &bucket_25 {
        let world = app.world_mut();
        world
            .query::<&mut FlagContext>()
            .single_mut(world)
            .unwrap()
            .attributes
            .insert(CONTEXT_INSTALLATION_ID.to_string(), installation.clone());
        app.update();
        let (enabled, source, variant) = read_flag(&mut app, ACCOUNT_CLOUD_FLAG);
        assert!(enabled);
        assert_eq!(source, Some(FlagSource::Cloud));
        assert_eq!(variant.as_deref(), Some("rollout-50"));
    }

    {
        let world = app.world_mut();
        let mut ctx = world.query::<&mut FlagContext>().single_mut(world).unwrap();
        ctx.attributes
            .insert(CONTEXT_PLAN.to_string(), "pro".to_string());
        ctx.attributes
            .insert(CONTEXT_ACCOUNT_ID.to_string(), "acct-vip".to_string());
    }
    app.update();
    assert_eq!(
        read_flag(&mut app, ACCOUNT_CLOUD_FLAG),
        (true, Some(FlagSource::Cloud), Some("pro-cloud".to_string()))
    );
}

#[cfg(feature = "release-flags")]
#[test]
fn release_flags_plugin_syncs_installation_and_account_identity_into_vmux_flag_context() {
    let mut app = App::new();
    app.world_mut().spawn((
        Name::new("Flag writer role"),
        vmux_account::flags::WriterRole::Daemon,
    ));
    app.add_plugins((
        vmux_job::JobsPlugin,
        AccountPlugin {
            release_flags: true,
            ..AccountPlugin::core()
        },
    ));
    app.update();

    let scope = app
        .world_mut()
        .query_filtered::<Entity, With<vmux_flag::InstallationScope>>()
        .single(app.world())
        .expect("installation scope");
    let provider = app
        .world_mut()
        .query_filtered::<Entity, With<vmux_flag::ReleaseProvider>>()
        .single(app.world())
        .expect("release provider");
    let endpoint = vmux_flag::http::Endpoint::new("http://127.0.0.1:9/v1/flags/snapshot").unwrap();
    app.world_mut()
        .entity_mut(provider)
        .remove::<vmux_flag::http::Endpoint>()
        .insert(endpoint);

    let account = uuid::Uuid::new_v4();
    let workspace = uuid::Uuid::new_v4();
    let source = app
        .world_mut()
        .spawn((
            Name::new("Daemon credential"),
            vmux_flag::http::Credential::new(
                "fixture-token".into(),
                account,
                uuid::Uuid::new_v4(),
                workspace,
                "production".into(),
                u64::MAX,
            )
            .unwrap(),
            vmux_ecs::Revision(1),
        ))
        .id();
    app.world_mut()
        .entity_mut(provider)
        .insert(vmux_flag::http::CredentialSource(source));
    app.world_mut()
        .entity_mut(scope)
        .insert(vmux_flag::flag::Context::installation(
            "10000000-0000-0000-0000-000000000001",
        ));

    app.world_mut()
        .write_message(ApplyFlagSnapshotRequest::from(FlagCloudSnapshot {
            revision: 1,
            rules: BTreeMap::from([(
                ACCOUNT_CLOUD_FLAG.to_string(),
                CloudFlagRule {
                    default_value: Some(FlagValue::Bool(false)),
                    default_variant: None,
                    targeting: vec![TargetingRule {
                        conditions: vec![AttributeCondition {
                            attribute: CONTEXT_ACCOUNT_ID.to_string(),
                            operator: MatchOperator::Equals,
                            values: vec![account.to_string()],
                        }],
                        value: FlagValue::Bool(true),
                        variant: Some("targeted-account".to_string()),
                        rollout: None,
                    }],
                    rollout: None,
                },
            )]),
        }));
    app.update();

    let world = app.world_mut();
    let ctx = world.query::<&FlagContext>().single(world).unwrap().clone();
    assert_eq!(
        ctx.attributes
            .get(CONTEXT_INSTALLATION_ID)
            .map(String::as_str),
        Some("10000000-0000-0000-0000-000000000001")
    );
    assert_eq!(
        ctx.attributes.get(CONTEXT_ACCOUNT_ID).map(String::as_str),
        Some(account.to_string().as_str())
    );
    assert_eq!(
        ctx.attributes.get("workspace_id").map(String::as_str),
        Some(workspace.to_string().as_str())
    );
    assert_eq!(
        read_flag(&mut app, ACCOUNT_CLOUD_FLAG),
        (
            true,
            Some(FlagSource::Cloud),
            Some("targeted-account".to_string())
        )
    );

    app.world_mut()
        .entity_mut(source)
        .remove::<vmux_flag::http::Credential>();
    app.update();

    let world = app.world_mut();
    let ctx = world.query::<&FlagContext>().single(world).unwrap().clone();
    assert!(!ctx.attributes.contains_key(CONTEXT_ACCOUNT_ID));
    assert!(!ctx.attributes.contains_key("workspace_id"));
    assert_eq!(
        read_flag(&mut app, ACCOUNT_CLOUD_FLAG),
        (false, Some(FlagSource::Cloud), None)
    );
}
