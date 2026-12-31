use std::collections::BTreeMap;

#[cfg(feature = "release-flags")]
use bevy_ecs::prelude::{Entity, Name, With};
use bevy_ecs::prelude::{Query, Res};
use bevy_ecs::system::RunSystemOnce;
#[cfg(feature = "release-flags")]
use vmux_account::flags::WriterRole;
use vmux_account::{ACCOUNT_CLOUD_FLAG, AccountPlugin, PROFILE_SYNC_FLAG};
#[cfg(feature = "release-flags")]
use vmux_api::control::{ControlLease, ControlToken};
#[cfg(feature = "release-flags")]
use vmux_flag::flag;
#[cfg(feature = "release-flags")]
use vmux_flag::http::{Credential, CredentialSource, Endpoint};
use vmux_flag::{
    ApplyFlagSnapshotRequest, AttributeCondition, CONTEXT_ACCOUNT_ID, CONTEXT_APP_VERSION,
    CONTEXT_BUILD_PROFILE, CONTEXT_INSTALLATION_ID, CONTEXT_PLAN, ClearLocalFlagOverrideRequest,
    CloudFlagRule, CloudSnapshot, Context, EnvOverrides, Index, Key, MatchOperator, RolloutRule,
    SetLocalFlagOverrideRequest, Source, State, TargetingRule, Value, ValueChanged,
};
use vmux_test::{App, EventRecorder, EventRecorderPlugin, ScheduleAmbiguityPlugin};

struct AccountFlagsFixture {
    app: App,
}

impl AccountFlagsFixture {
    fn core() -> Self {
        let mut app = App::default().with_plugins((
            ScheduleAmbiguityPlugin::IGNORE,
            AccountPlugin::core(),
            EventRecorderPlugin::<ValueChanged>::default(),
        ));
        app.update();
        Self { app }
    }

    fn read(&mut self, key: &str) -> (bool, Option<Source>, Option<String>) {
        let target = key.to_string();
        self.app
            .world_mut()
            .run_system_once(move |index: Option<Res<Index>>, states: Query<&State>| {
                let state = index
                    .as_deref()
                    .and_then(|index| index.0.get(&target).copied())
                    .and_then(|entity| states.get(entity).ok());
                (
                    state.is_some_and(|state| state.enabled),
                    state.map(|state| state.source),
                    state.and_then(|state| state.variant.clone()),
                )
            })
            .expect("read account flag from vmux_flag")
    }

    fn apply_snapshot(&mut self, revision: u64, rules: BTreeMap<String, CloudFlagRule>) {
        self.app.send(ApplyFlagSnapshotRequest::from(CloudSnapshot {
            revision,
            rules,
        }));
    }

    fn context(&mut self) -> Context {
        let world = self.app.world_mut();
        world.query::<&Context>().single(world).unwrap().clone()
    }

    fn update_context(&mut self, update: impl FnOnce(&mut Context)) {
        let world = self.app.world_mut();
        let mut ctx = world.query::<&mut Context>().single_mut(world).unwrap();
        update(&mut ctx);
        self.app.update();
    }

    fn observed_changes(&self) -> &[ValueChanged] {
        &self.app.assert_resource::<EventRecorder<ValueChanged>>().0
    }
}

#[test]
fn account_flags_register_and_follow_env_over_local_over_cloud_over_default_precedence() {
    let mut fixture = AccountFlagsFixture::core();

    assert_eq!(
        fixture.read(ACCOUNT_CLOUD_FLAG),
        (false, Some(Source::Default), None)
    );
    assert_eq!(
        fixture.read(PROFILE_SYNC_FLAG),
        (false, Some(Source::Default), None)
    );

    let world = fixture.app.world_mut();
    let definitions: BTreeMap<String, (vmux_flag::Kind, String, String)> = world
        .query::<&vmux_flag::Spec>()
        .iter(world)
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
            vmux_flag::Kind::Release,
            "vmux".to_string(),
            "Enable Vmux cloud account authentication and connectivity".to_string(),
        ))
    );
    assert_eq!(
        definitions.get(PROFILE_SYNC_FLAG),
        Some(&(
            vmux_flag::Kind::Release,
            "vmux".to_string(),
            "Enable cloud synchronization for local profiles".to_string(),
        ))
    );

    let context = fixture.context();
    assert!(context.attributes.contains_key(CONTEXT_APP_VERSION));
    assert!(context.attributes.contains_key(CONTEXT_BUILD_PROFILE));

    fixture.apply_snapshot(
        1,
        BTreeMap::from([
            (
                ACCOUNT_CLOUD_FLAG.to_string(),
                CloudFlagRule {
                    default_value: Some(Value::Bool(true)),
                    default_variant: Some("cloud-ga".to_string()),
                    targeting: Vec::new(),
                    rollout: None,
                },
            ),
            (
                PROFILE_SYNC_FLAG.to_string(),
                CloudFlagRule {
                    default_value: Some(Value::Bool(true)),
                    default_variant: Some("sync-v1".to_string()),
                    targeting: Vec::new(),
                    rollout: None,
                },
            ),
        ]),
    );

    assert_eq!(
        fixture.read(ACCOUNT_CLOUD_FLAG),
        (true, Some(Source::Cloud), Some("cloud-ga".to_string()))
    );
    assert_eq!(
        fixture.read(PROFILE_SYNC_FLAG),
        (true, Some(Source::Cloud), Some("sync-v1".to_string()))
    );

    fixture.app.send(SetLocalFlagOverrideRequest {
        key: Key::from(ACCOUNT_CLOUD_FLAG),
        value: Value::Bool(false),
    });

    assert_eq!(
        fixture.read(ACCOUNT_CLOUD_FLAG),
        (false, Some(Source::Local), None)
    );
    assert_eq!(
        fixture.read(PROFILE_SYNC_FLAG),
        (true, Some(Source::Cloud), Some("sync-v1".to_string()))
    );

    let env_overrides = EnvOverrides::try_from("account.cloud=true,profile.sync=0")
        .expect("parse account env overrides");
    {
        let world = fixture.app.world_mut();
        *world
            .query::<&mut EnvOverrides>()
            .single_mut(world)
            .unwrap() = env_overrides;
    }
    fixture.app.update();

    assert_eq!(
        fixture.read(ACCOUNT_CLOUD_FLAG),
        (true, Some(Source::Env), None)
    );
    assert_eq!(
        fixture.read(PROFILE_SYNC_FLAG),
        (false, Some(Source::Env), None)
    );

    {
        let world = fixture.app.world_mut();
        world
            .query::<&mut EnvOverrides>()
            .single_mut(world)
            .unwrap()
            .0
            .clear();
    }
    fixture.app.update();

    assert_eq!(
        fixture.read(ACCOUNT_CLOUD_FLAG),
        (false, Some(Source::Local), None)
    );
    assert_eq!(
        fixture.read(PROFILE_SYNC_FLAG),
        (true, Some(Source::Cloud), Some("sync-v1".to_string()))
    );

    fixture.app.send(ClearLocalFlagOverrideRequest {
        key: Key::from(ACCOUNT_CLOUD_FLAG),
    });

    assert_eq!(
        fixture.read(ACCOUNT_CLOUD_FLAG),
        (true, Some(Source::Cloud), Some("cloud-ga".to_string()))
    );

    let account_transitions: Vec<(Value, Source)> = fixture
        .observed_changes()
        .iter()
        .filter(|change| change.key.as_ref() == ACCOUNT_CLOUD_FLAG)
        .map(|change| (change.current.clone(), change.source))
        .collect();
    assert_eq!(
        account_transitions,
        vec![
            (Value::Bool(true), Source::Cloud),
            (Value::Bool(false), Source::Local),
            (Value::Bool(true), Source::Env),
            (Value::Bool(false), Source::Local),
            (Value::Bool(true), Source::Cloud),
        ]
    );
}

#[test]
fn account_cloud_targeting_and_identity_bucketing_recompute_reactively() {
    let mut fixture = AccountFlagsFixture::core();

    fixture.apply_snapshot(
        1,
        BTreeMap::from([(
            ACCOUNT_CLOUD_FLAG.to_string(),
            CloudFlagRule {
                default_value: Some(Value::Bool(false)),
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
                    value: Value::Bool(true),
                    variant: Some("pro-cloud".to_string()),
                    rollout: None,
                }],
                rollout: Some(RolloutRule {
                    percentage: 25,
                    bucket_by: String::new(),
                    salt: "account-cloud-2026".to_string(),
                    value: Value::Bool(true),
                    variant: Some("rollout-25".to_string()),
                }),
            },
        )]),
    );

    let mut bucket_25 = Vec::new();
    for idx in 0..200 {
        let installation = format!("install-{idx}");
        fixture.update_context(|ctx| {
            ctx.attributes.remove(CONTEXT_PLAN);
            ctx.attributes.remove(CONTEXT_ACCOUNT_ID);
            ctx.attributes
                .insert(CONTEXT_INSTALLATION_ID.to_string(), installation.clone());
        });
        let (first, source, _) = fixture.read(ACCOUNT_CLOUD_FLAG);
        assert_eq!(source, Some(Source::Cloud));
        fixture.app.update();
        let (second, _, _) = fixture.read(ACCOUNT_CLOUD_FLAG);
        assert_eq!(first, second);
        if first {
            bucket_25.push(installation);
        }
    }
    assert!(!bucket_25.is_empty());
    assert!(bucket_25.len() < 200);

    fixture
        .app
        .world_mut()
        .write_message(ApplyFlagSnapshotRequest::from(CloudSnapshot {
            revision: 2,
            rules: BTreeMap::from([(
                ACCOUNT_CLOUD_FLAG.to_string(),
                CloudFlagRule {
                    default_value: Some(Value::Bool(false)),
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
                        value: Value::Bool(true),
                        variant: Some("pro-cloud".to_string()),
                        rollout: None,
                    }],
                    rollout: Some(RolloutRule {
                        percentage: 50,
                        bucket_by: String::new(),
                        salt: "account-cloud-2026".to_string(),
                        value: Value::Bool(true),
                        variant: Some("rollout-50".to_string()),
                    }),
                },
            )]),
        }));
    for installation in &bucket_25 {
        fixture.update_context(|ctx| {
            ctx.attributes
                .insert(CONTEXT_INSTALLATION_ID.to_string(), installation.clone());
        });
        let (enabled, source, variant) = fixture.read(ACCOUNT_CLOUD_FLAG);
        assert!(enabled);
        assert_eq!(source, Some(Source::Cloud));
        assert_eq!(variant.as_deref(), Some("rollout-50"));
    }

    fixture.update_context(|ctx| {
        ctx.attributes
            .insert(CONTEXT_PLAN.to_string(), "pro".to_string());
        ctx.attributes
            .insert(CONTEXT_ACCOUNT_ID.to_string(), "acct-vip".to_string());
    });
    assert_eq!(
        fixture.read(ACCOUNT_CLOUD_FLAG),
        (true, Some(Source::Cloud), Some("pro-cloud".to_string()))
    );
}

#[cfg(feature = "release-flags")]
#[test]
fn release_flags_plugin_syncs_installation_and_account_identity_into_vmux_flag_context() {
    let mut app = App::default().with_plugin(ScheduleAmbiguityPlugin::IGNORE);
    app.world_mut()
        .spawn((Name::new("Flag writer role"), WriterRole::Daemon));
    app.add_plugins((
        vmux_job::JobsPlugin,
        AccountPlugin {
            release_flags: true,
            ..AccountPlugin::core()
        },
    ));
    app.update();
    let mut fixture = AccountFlagsFixture { app };

    let world = fixture.app.world_mut();
    let scope = world
        .query_filtered::<Entity, With<vmux_flag::InstallationScope>>()
        .single(world)
        .expect("installation scope");
    let provider = world
        .query_filtered::<Entity, With<vmux_flag::ReleaseProvider>>()
        .single(world)
        .expect("release provider");
    let endpoint = Endpoint::try_from("http://127.0.0.1:9/v1/flags/snapshot").unwrap();
    world
        .entity_mut(provider)
        .remove::<Endpoint>()
        .insert(endpoint);

    let account = uuid::Uuid::new_v4();
    let workspace = uuid::Uuid::new_v4();
    let source = world
        .spawn((
            Name::new("Daemon credential"),
            Credential::try_from(ControlLease {
                token: ControlToken::try_from("fixture-token".to_string()).unwrap(),
                account_id: account,
                device_id: uuid::Uuid::new_v4(),
                workspace_id: workspace,
                environment: "production".into(),
                expires_at: u64::MAX,
            })
            .unwrap(),
            vmux_ecs::Revision(1),
        ))
        .id();
    world.entity_mut(provider).insert(CredentialSource(source));
    world
        .entity_mut(scope)
        .insert(flag::Context::from("10000000-0000-0000-0000-000000000001"));

    fixture.apply_snapshot(
        1,
        BTreeMap::from([(
            ACCOUNT_CLOUD_FLAG.to_string(),
            CloudFlagRule {
                default_value: Some(Value::Bool(false)),
                default_variant: None,
                targeting: vec![TargetingRule {
                    conditions: vec![AttributeCondition {
                        attribute: CONTEXT_ACCOUNT_ID.to_string(),
                        operator: MatchOperator::Equals,
                        values: vec![account.to_string()],
                    }],
                    value: Value::Bool(true),
                    variant: Some("targeted-account".to_string()),
                    rollout: None,
                }],
                rollout: None,
            },
        )]),
    );

    let ctx = fixture.context();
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
        fixture.read(ACCOUNT_CLOUD_FLAG),
        (
            true,
            Some(Source::Cloud),
            Some("targeted-account".to_string())
        )
    );

    fixture
        .app
        .world_mut()
        .entity_mut(source)
        .remove::<Credential>();
    fixture.app.update();

    let ctx = fixture.context();
    assert!(!ctx.attributes.contains_key(CONTEXT_ACCOUNT_ID));
    assert!(!ctx.attributes.contains_key("workspace_id"));
    assert_eq!(
        fixture.read(ACCOUNT_CLOUD_FLAG),
        (false, Some(Source::Cloud), None)
    );
}
