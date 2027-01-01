use std::fs;
use std::sync::mpsc;
use std::time::Duration;

use bevy_app::prelude::App;
use bevy_ecs::prelude::{Entity, Name};
use vmux_contract::agent::SwapStackSession;
use vmux_contract::session::{AgentId, RunError, RunState, Session, SessionId};
use vmux_ecs::{Cwd, ProcessAnchor, ProcessId};
use vmux_job::{Lane, WorkerRuntime};
use vmux_manifest::manifest::ManifestPlugin;
use vmux_os::installer::activation::PackageActivationPlugin;
use vmux_os::installer::http::HttpBytes;
use vmux_profile::{ActiveProfile, Paths, Profile};
use vmux_test::Driver;
use vmux_tool::io::ObservationIoPlugin;
use vmux_transport::ServiceRequest;

use super::*;
use crate::host::acp::install::InstallPlugin;
use crate::host::acp::installer::ResolvedAgent;
use crate::host::acp::{
    AcpInstallJob, AcpInstallKey, AcpInstallOutcome, AcpInstallTaskOutcome, AcpInstallWaiter,
    AcpLaunchStarted, AcpPackageChanged, InstallState, PendingAcpInstall,
};
use crate::policy::AcpWorkspacePolicy;

struct InstallFixture {
    app: App,
    profile: Entity,
    catalog: Entity,
    job: Entity,
    session: Entity,
}

impl InstallFixture {
    fn new() -> Self {
        let mut app = App::new();
        app.add_plugins((
            vmux_job::JobsPlugin,
            ObservationIoPlugin,
            PackageActivationPlugin,
            InstallPlugin,
        ))
        .add_message::<ServiceRequest>()
        .add_message::<SwapStackSession>();
        let paths = Paths::from(());
        let agents = paths.data.join("agents");
        let profile = app
            .world_mut()
            .spawn((
                Name::new("Test"),
                ActiveProfile(Profile::from("test")),
                ProfileDirectories(paths),
            ))
            .id();
        let catalog = app
            .world_mut()
            .spawn((
                Catalog {
                    revision: 1,
                    ready: true,
                    loading: false,
                    requested: false,
                },
                Source {
                    url: "https://example.invalid/registry".into(),
                    cache: agents.join("registry.json"),
                    profile: Some(profile),
                },
            ))
            .id();
        app.world_mut().spawn(AcpRegistryPolicy {
            url: "https://example.invalid/registry".into(),
        });
        let key = AcpInstallKey::from(&PendingAcpInstall {
            profile: Some(profile),
            agents,
            catalog: Some(catalog),
            catalog_revision: 1,
            selected_agent: None,
            agent_id: "agent".into(),
            fallback: None,
            shell: String::new(),
        });
        let job = app
            .world_mut()
            .spawn((
                key,
                InstallState::preparing(),
                AcpInstallJob {
                    package: None,
                    task: None,
                    outcome: Some(AcpInstallOutcome {
                        launch: Err("selected outcome".into()),
                    }),
                },
            ))
            .id();
        let session = app
            .world_mut()
            .spawn((
                Session,
                SessionId("session".into()),
                AgentId("agent".into()),
                Cwd(PathBuf::from("/workspace")),
                ProcessAnchor(ProcessId::default()),
                RunState::Idle,
                AcpLaunchStarted,
                AcpInstallWaiter {
                    job,
                    sid: "session".into(),
                    agent_id: "agent".into(),
                },
            ))
            .id();
        Self {
            app,
            profile,
            catalog,
            job,
            session,
        }
    }

    fn replace_profile(&mut self) {
        let value = self
            .app
            .world()
            .get::<ActiveProfile>(self.profile)
            .unwrap()
            .clone();
        let directories = self
            .app
            .world()
            .get::<ProfileDirectories>(self.profile)
            .unwrap()
            .clone();
        self.app.world_mut().despawn(self.profile);
        self.app
            .world_mut()
            .spawn((Name::new("Replacement"), value, directories));
    }
}

#[test]
fn install_delivery_requires_the_original_profile_and_catalog() {
    let mut current = InstallFixture::new();
    current.app.update();
    assert_eq!(
        current.app.world().get::<RunState>(current.session),
        Some(&RunState::Errored)
    );
    assert_eq!(
        current
            .app
            .world()
            .get::<RunError>(current.session)
            .map(|error| error.0.as_str()),
        Some("ACP installation failed: selected outcome")
    );
    for profile_replaced in [true, false] {
        let mut fixture = InstallFixture::new();
        if profile_replaced {
            fixture.replace_profile();
        } else {
            fixture
                .app
                .world_mut()
                .get_mut::<Catalog>(fixture.catalog)
                .unwrap()
                .revision += 1;
        }
        fixture.app.update();
        assert!(matches!(
            fixture.app.world().get::<RunState>(fixture.session),
            Some(RunState::Idle)
        ));
        assert!(
            fixture
                .app
                .world()
                .get::<AcpInstallWaiter>(fixture.session)
                .is_none()
        );
        assert!(fixture.app.world().get_entity(fixture.job).is_err());
    }
}

#[test]
fn install_resolution_prefers_registry_and_uses_the_accepted_fallback_after_failure() {
    for registry_available in [true, false] {
        let mut fixture = InstallFixture::new();
        {
            let mut key = fixture
                .app
                .world_mut()
                .get_mut::<AcpInstallKey>(fixture.job)
                .unwrap();
            key.fallback_command = "/configured/agent".into();
            key.fallback_args = vec!["--fallback".into()];
            key.fallback_env = vec![("MODE".into(), "fallback".into())];
        }
        fixture
            .app
            .world_mut()
            .get_mut::<AcpInstallJob>(fixture.job)
            .unwrap()
            .outcome = None;
        let agent = if registry_available {
            Ok(ResolvedAgent {
                command: "/registry/agent".into(),
                args: vec!["--registered".into()],
                env: vec![("MODE".into(), "registry".into())],
                path_prepend: Some("/managed/bin".into()),
                package_added: true,
            })
        } else {
            Err("registry install refused".into())
        };
        fixture
            .app
            .world_mut()
            .entity_mut(fixture.job)
            .insert(AcpInstallTaskOutcome {
                agent,
                login_env: vec![("PATH".into(), "/login/bin".into())],
            });
        fixture.app.update();
        let launch = fixture
            .app
            .world()
            .get::<AcpInstallJob>(fixture.job)
            .unwrap()
            .outcome
            .as_ref()
            .unwrap()
            .launch
            .as_ref()
            .unwrap();
        let (command, argument, mode, path) = if registry_available {
            (
                "/registry/agent",
                "--registered",
                "registry",
                "/managed/bin:/login/bin",
            )
        } else {
            ("/configured/agent", "--fallback", "fallback", "/login/bin")
        };
        assert_eq!(launch.command, command);
        assert_eq!(launch.args, [argument]);
        assert!(launch.env.contains(&("MODE".into(), mode.into())));
        assert!(launch.env.contains(&("PATH".into(), path.into())));
        assert!(
            fixture
                .app
                .world()
                .get::<AcpInstallTaskOutcome>(fixture.job)
                .is_none()
        );
    }
}

#[test]
fn install_resolution_refuses_registry_failure_without_a_fallback_and_obsolete_results() {
    let mut failure = InstallFixture::new();
    failure
        .app
        .world_mut()
        .get_mut::<AcpInstallJob>(failure.job)
        .unwrap()
        .outcome = None;
    failure
        .app
        .world_mut()
        .entity_mut(failure.job)
        .insert(AcpInstallTaskOutcome {
            agent: Err("registry install refused".into()),
            login_env: Vec::new(),
        });
    failure.app.update();
    assert_eq!(
        failure.app.world().get::<RunState>(failure.session),
        Some(&RunState::Errored)
    );
    assert_eq!(
        failure
            .app
            .world()
            .get::<RunError>(failure.session)
            .map(|error| error.0.as_str()),
        Some("ACP installation failed: registry install refused")
    );
    for replace_profile in [true, false] {
        let mut fixture = InstallFixture::new();
        fixture
            .app
            .world_mut()
            .get_mut::<AcpInstallJob>(fixture.job)
            .unwrap()
            .outcome = None;
        fixture
            .app
            .world_mut()
            .entity_mut(fixture.job)
            .insert(AcpInstallTaskOutcome {
                agent: Ok(ResolvedAgent {
                    command: "/registry/agent".into(),
                    args: Vec::new(),
                    env: Vec::new(),
                    path_prepend: None,
                    package_added: true,
                }),
                login_env: Vec::new(),
            });
        if replace_profile {
            fixture.replace_profile();
        } else {
            fixture
                .app
                .world_mut()
                .get_mut::<Catalog>(fixture.catalog)
                .unwrap()
                .revision += 1;
        }
        fixture.app.update();
        assert!(matches!(
            fixture.app.world().get::<RunState>(fixture.session),
            Some(RunState::Idle)
        ));
        assert!(fixture.app.world().get_entity(fixture.job).is_err());
        assert_eq!(
            fixture
                .app
                .world()
                .resource::<Messages<AcpPackageChanged>>()
                .len(),
            0
        );
    }
}

#[test]
fn retired_install_keeps_native_ownership_until_completion() {
    let mut fixture = InstallFixture::new();
    let (release, wait) = mpsc::channel();
    let (started, entered) = mpsc::channel();
    let task = vmux_job::WorkerTask::try_from((
        &fixture.app.world().resource::<WorkerRuntime>().0,
        Lane::Process,
        None,
        move || {
            started.send(()).unwrap();
            wait.recv_timeout(Duration::from_secs(5)).unwrap();
            AcpInstallTaskOutcome {
                agent: Err("late outcome".into()),
                login_env: Vec::new(),
            }
        },
    ))
    .unwrap();
    entered.recv_timeout(Duration::from_secs(5)).unwrap();
    {
        let mut job = fixture
            .app
            .world_mut()
            .get_mut::<AcpInstallJob>(fixture.job)
            .unwrap();
        job.task = Some(task);
        job.outcome = None;
    }
    fixture.replace_profile();
    fixture.app.update();
    assert!(
        fixture
            .app
            .world()
            .get::<AcpInstallJob>(fixture.job)
            .is_some()
    );
    assert!(
        fixture
            .app
            .world()
            .get::<AcpInstallWaiter>(fixture.session)
            .is_none()
    );
    release.send(()).unwrap();
    let job = fixture.job;
    Driver(&mut fixture.app)
        .drive_until(Duration::from_secs(5), |world| {
            world.get::<AcpInstallJob>(job).is_none()
        })
        .expect("retired native install did not drain");
    assert!(matches!(
        fixture.app.world().get::<RunState>(fixture.session),
        Some(RunState::Idle)
    ));
}

#[test]
fn cached_registry_roundtrips_and_corrupt_cache_settles_without_panicking() {
    let dir = vmux_test::TempDir::new("vmux-acp-registry-cache").unwrap();
    let paths = Paths::from((Profile::from("test"), dir.path().to_path_buf()));
    let cache = paths.data.join("agents").join("registry.json");

    let build_app = |outcome: GetOutcome| -> (App, Entity) {
        let mut app = App::new();
        app.add_plugins((vmux_job::JobsPlugin, RegistryPlugin));
        let profile = app
            .world_mut()
            .spawn((
                Name::new("Test"),
                ActiveProfile(Profile::from("test")),
                ProfileDirectories(paths.clone()),
            ))
            .id();
        app.world_mut().spawn(AcpRegistryPolicy {
            url: "https://example.invalid/registry".into(),
        });
        let entity = app
            .world_mut()
            .spawn((
                Catalog {
                    revision: 0,
                    ready: false,
                    loading: true,
                    requested: false,
                },
                Source {
                    url: "https://example.invalid/registry".into(),
                    cache: cache.clone(),
                    profile: Some(profile),
                },
                Downloading,
                OperationState::Running,
                outcome,
            ))
            .id();
        (app, entity)
    };

    let (mut app, entity) = build_app(GetOutcome(Ok(HttpBytes(Some(
        br#"{"agents":[{"id":"claude-acp","name":"Claude","distribution":{"npx":{"package":"@agentclientprotocol/claude-agent-acp"}}}]}"#
            .to_vec(),
    )))));

    Driver(&mut app)
        .drive_until(Duration::from_secs(5), |world| {
            world
                .get::<Catalog>(entity)
                .is_some_and(|catalog| catalog.ready)
        })
        .expect("registry download and cache save timed out");
    assert!(cache.is_file());
    assert_eq!(
        app.world_mut()
            .query::<&RegistryAgent>()
            .iter(app.world())
            .count(),
        1
    );

    let (mut offline, offline_entity) = build_app(GetOutcome(Err("offline".into())));
    Driver(&mut offline)
        .drive_until(Duration::from_secs(5), |world| {
            world
                .get::<Catalog>(offline_entity)
                .is_some_and(|catalog| catalog.ready)
        })
        .expect("registry offline cache reload timed out");
    assert_eq!(
        offline
            .world_mut()
            .query::<&RegistryAgent>()
            .iter(offline.world())
            .map(|agent| agent.id.as_str())
            .collect::<Vec<_>>(),
        vec!["claude-acp"]
    );

    fs::write(&cache, [0xff, 0xfe, 0x80]).unwrap();
    let (mut corrupt, corrupt_entity) = build_app(GetOutcome(Err("offline".into())));
    Driver(&mut corrupt)
        .drive_until(Duration::from_secs(5), |world| {
            world
                .get::<Catalog>(corrupt_entity)
                .is_some_and(|catalog| catalog.ready)
        })
        .expect("corrupt registry cache fallback timed out");
    assert_eq!(
        corrupt
            .world_mut()
            .query::<&RegistryAgent>()
            .iter(corrupt.world())
            .count(),
        0
    );
}

struct ForeignFeature;

impl ForeignFeature {
    const SOURCE: &'static str = "(policies: Some((unrelated: true)))";
}

#[test]
fn acp_feature_manifest_attaches_typed_sections_to_one_entity() {
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        ManifestPlugin::new(crate::Feature::MANIFEST),
        ManifestPlugin::<ForeignFeature>::from_source(ForeignFeature::SOURCE),
    ))
    .configure_sets(Startup, PolicyLoaded)
    .add_systems(Startup, load_policy.in_set(PolicyLoaded));
    app.update();

    let entries = app
        .world_mut()
        .query::<(&FeatureManifest, &AcpRegistryPolicy, &AcpWorkspacePolicy)>()
        .iter(app.world())
        .collect::<Vec<_>>();
    assert_eq!(entries.len(), 1);
    assert!(entries[0].1.url.starts_with("https://"));
    assert!(entries[0].2.cli_index.contains("vmux"));
    assert!(entries[0].2.unbound.contains("vmux project select"));
}
