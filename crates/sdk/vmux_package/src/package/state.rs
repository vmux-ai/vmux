use bevy_ecs::prelude::*;
use std::ffi::OsString;
use std::path::PathBuf;
use vmux_dx::execution::Failure;

#[derive(Component, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Phase {
    #[default]
    Start,
    Cli,
    Vm,
    Desktop,
    ServiceBuild,
    Helper,
    Web,
    Stamp,
    Scan,
    Hash,
    Verify,
    Copy,
    Metadata,
    Staging,
    KeychainList,
    KeychainTemporary,
    KeychainPassword,
    KeychainCreate,
    KeychainConfigure,
    KeychainUnlock,
    KeychainImport,
    KeychainPartition,
    KeychainActivate,
    KeychainIdentity,
    KeychainConfirm,
    Packager,
    Packaged,
    Title,
    Postprocess,
    InspectBundle,
    VerifyBundle,
    Certificate,
    Extracted,
    Publication,
    Cef,
    ValidateSource,
    InjectWeb,
    BundleCef,
    WebCopy,
    InspectEmbedded,
    Embedded,
    ValidateEmbedded,
    Locales,
    Resources,
    Service,
    ServiceCopy,
    ServiceConfig,
    SignScan,
    SignInspect,
    Sign,
    Signature,
    NotaryArchive,
    NotarySubmit,
    NotaryReceipt,
    Staple,
    Assess,
    NotaryCleanup,
    Done,
}

pub(super) struct CompileArguments(pub(super) Option<Vec<String>>);

impl From<(Phase, &vmux_dx::project_config::DxProjectConfig)> for CompileArguments {
    fn from((phase, config): (Phase, &vmux_dx::project_config::DxProjectConfig)) -> Self {
        let desktop = config.targets.desktop.as_ref();
        let args = match phase {
            Phase::Start => {
                if let Some(helper) = desktop.and_then(|d| d.helpers.first()) {
                    if !helper.release_args.is_empty() {
                        Some(helper.release_args.clone())
                    } else {
                        Some(vec![
                            "build".into(),
                            "-p".into(),
                            helper.package.clone(),
                            "--release".into(),
                        ])
                    }
                } else {
                    let cli_pkg = config
                        .targets
                        .cli
                        .as_ref()
                        .map(|cli| cli.package.clone())
                        .unwrap_or_else(|| config.project.name.clone());
                    Some(vec![
                        "build".into(),
                        "-p".into(),
                        cli_pkg,
                        "--no-default-features".into(),
                        "--features".into(),
                        "runtime".into(),
                        "--release".into(),
                    ])
                }
            }
            Phase::Vm => desktop.and_then(|d| d.helpers.get(1)).map(|helper| {
                if !helper.release_args.is_empty() {
                    helper.release_args.clone()
                } else {
                    vec![
                        "build".into(),
                        "-p".into(),
                        helper.package.clone(),
                        "--release".into(),
                    ]
                }
            }),
            Phase::Desktop => Some(vec![
                "build".into(),
                "-p".into(),
                config.targets.desktop_package(&config.project.name).into(),
                "--release".into(),
            ]),
            Phase::ServiceBuild => desktop
                .and_then(|d| d.service_daemon.as_ref())
                .map(|service| {
                    let mut args = vec![
                        "build".into(),
                        "-p".into(),
                        service.package.clone(),
                        "--bin".into(),
                        service.bin.clone(),
                        "--release".into(),
                    ];
                    if let Some(features) = &service.features {
                        args.extend(["--features".into(), features.clone()]);
                    }
                    args
                }),
            Phase::Helper => config
                .packaging
                .as_ref()
                .and_then(|pkg| pkg.cef.as_ref())
                .map(|cef| {
                    let mut args = vec![
                        "build".into(),
                        "-p".into(),
                        cef.helper_package.clone(),
                        "--bin".into(),
                        cef.helper_bin.clone(),
                        "--no-default-features".into(),
                    ];
                    if let Some(profile) = &cef.helper_release_profile {
                        args.extend(["--profile".into(), profile.clone()]);
                    }
                    args
                }),
            _ => None,
        };
        Self(args)
    }
}

#[derive(Component)]
pub(super) struct Failed(pub(super) Failure);

#[derive(Component)]
pub(super) struct RecoveryFailure(pub(super) Failure);

#[derive(Component)]
pub(super) struct Complete;

#[derive(Component)]
pub(super) struct Io;

#[derive(Component)]
pub(super) struct Owner(pub(super) Entity);

#[derive(Component)]
pub(super) struct AcceptedIo {
    pub(super) context: Entity,
    pub(super) attempt: u64,
}

#[derive(Component)]
pub(super) struct Submitted;

#[derive(Component)]
pub(super) struct Received;

#[derive(Component)]
pub(super) struct Optional;

#[derive(Component)]
pub(super) struct Source(pub(super) PathBuf);

#[derive(Component)]
pub(super) struct Directory;

#[derive(Component)]
pub(super) struct Scanned;

#[derive(Component)]
pub(super) struct File;

#[derive(Component)]
pub(super) struct Expected(pub(super) String);

#[derive(Component, Clone, Copy)]
pub(super) struct Purpose {
    pub(super) kind: PurposeKind,
    pub(super) entity: Option<Entity>,
}

impl Purpose {
    pub(super) fn new(kind: PurposeKind) -> Self {
        Self { kind, entity: None }
    }

    pub(super) fn targeted(kind: PurposeKind, entity: Entity) -> Self {
        Self {
            kind,
            entity: Some(entity),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PurposeKind {
    Compile,
    Required,
    Stamp,
    Directory,
    Hash,
    Copy,
    CargoCache,
    CargoProbe,
    CefManifest,
    CefBinary,
    CefArch,
    CefVersion,
    CefExport,
    Embedded,
    Locales,
    Service,
    Launch,
    Inspect,
    Signature,
    Notary,
    Metadata,
    AppManifest,
    Revision,
    Branch,
    Staging,
    Keychains,
    SigningDirectory,
    Password,
    Provision,
    Identity,
    Packager,
    AppPlist,
    Postprocess,
    BundleRequired,
    BundleForbidden,
    BundleLaunch,
    CliHash,
    DesktopHash,
    VerifyBundle,
    CertificateDirectory,
    Certificate,
    Restore,
    Delete,
}

#[derive(Component, Clone, Copy, PartialEq, Eq, Default)]
#[require(CargoPhase)]
pub(super) struct CargoPreparation;

#[derive(Component, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum CargoPhase {
    #[default]
    Cache,
    Version,
    Compiler,
    Ready,
}

#[derive(Component)]
pub(super) struct Arguments(pub(super) Vec<OsString>);
