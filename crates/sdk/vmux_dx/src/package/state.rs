use crate::execution::Failure;
use bevy_ecs::prelude::*;
use std::ffi::OsString;
use std::path::PathBuf;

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

impl Phase {
    pub(super) fn advance_compile(self) -> Self {
        match self {
            Self::Cli => Self::Vm,
            Self::Vm => Self::Desktop,
            Self::Desktop => Self::ServiceBuild,
            Self::ServiceBuild => Self::Helper,
            Self::Helper => Self::Web,
            value => value,
        }
    }

    pub(super) fn compile_arguments(
        &mut self,
        config: &crate::project_config::DxProjectConfig,
    ) -> Option<Vec<String>> {
        let desktop = config.targets.desktop.as_ref();
        match *self {
            Self::Start => {
                *self = Self::Cli;
                if let Some(helper) = desktop.and_then(|d| d.helpers.first()) {
                    if !helper.release_args.is_empty() {
                        return Some(helper.release_args.clone());
                    }
                    return Some(vec![
                        "build".into(),
                        "-p".into(),
                        helper.package.clone(),
                        "--release".into(),
                    ]);
                }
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
            Self::Vm => {
                let helper = desktop.and_then(|d| d.helpers.get(1))?;
                if !helper.release_args.is_empty() {
                    return Some(helper.release_args.clone());
                }
                Some(vec![
                    "build".into(),
                    "-p".into(),
                    helper.package.clone(),
                    "--release".into(),
                ])
            }
            Self::Desktop => Some(vec![
                "build".into(),
                "-p".into(),
                config.desktop_package().into(),
                "--release".into(),
            ]),
            Self::ServiceBuild => {
                let service = desktop.and_then(|d| d.service_daemon.as_ref())?;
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
                Some(args)
            }
            Self::Helper => {
                let cef = config.cef()?;
                let mut args = vec!["build".into(), "-p".into(), cef.helper_package.clone()];
                if let Some(profile) = &cef.helper_release_profile {
                    args.extend(["--profile".into(), profile.clone()]);
                }
                Some(args)
            }
            _ => None,
        }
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

    pub(super) fn target(&self, kind: PurposeKind) -> Option<&Entity> {
        if self.kind != kind {
            return None;
        }
        self.entity.as_ref()
    }

    pub(super) fn is(&self, kind: PurposeKind) -> bool {
        self.kind == kind && self.entity.is_none()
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
