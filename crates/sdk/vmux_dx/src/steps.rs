use std::ffi::OsString;
use std::path::PathBuf;

use bevy_ecs::prelude::*;
use vmux_ecs::cli::CliInvocation;

use crate::Step;

#[derive(Component, Clone)]
#[require(Step)]
pub(crate) struct StorageCheckStep;

#[derive(Component, Clone)]
#[require(Step)]
pub(crate) struct StoragePreflightStep;

#[derive(Component, Clone)]
#[require(Step)]
pub(crate) struct StorageFinishStep(pub String);

#[derive(Component, Clone)]
#[require(Step)]
pub(crate) struct StorageStatusStep;

#[derive(Component, Clone)]
#[require(Step)]
pub(crate) struct StorageCleanStep {
    pub apply: bool,
    pub allowed_targets: Option<Vec<PathBuf>>,
}

#[derive(Component, Clone)]
#[require(Step)]
pub struct DesktopPackageStep(pub String);

#[derive(Component, Clone)]
#[require(Step)]
pub struct CliCompileStep;

#[derive(Component, Clone)]
#[require(Step)]
pub struct CliPackageStep(pub bool);

#[derive(Component, Clone)]
#[require(Step)]
pub(crate) struct ResetLayoutStep;

#[derive(Component, Clone)]
#[require(Step)]
pub(crate) struct SeedStep;

#[derive(Component, Clone)]
#[require(Step)]
pub(crate) struct NativeToolsStep;

#[derive(Component, Clone)]
#[require(Step)]
pub(crate) struct HelperStep;

#[derive(Component, Clone)]
#[require(Step)]
pub(crate) struct PackageToolsStep;

#[derive(Component, Clone)]
#[require(Step)]
pub(crate) struct DioxusStep(pub String);

#[derive(Component, Clone)]
#[require(Step)]
pub(crate) struct BinaryenStep;

#[derive(Component, Clone)]
#[require(Step)]
pub(crate) struct TailwindStep;

#[derive(Component, Clone)]
#[require(Step)]
pub(crate) struct AutoTailwindStep {
    pub platform: String,
    pub minify: bool,
}

#[derive(Component, Clone)]
#[require(Step)]
pub(crate) struct ResourcesIosStep;

#[derive(Component, Clone)]
#[require(Step)]
pub(crate) struct ReleaseIosStep;

#[derive(Component, Clone)]
#[require(Step)]
pub(crate) struct VerifyIosStep(pub bool);

#[derive(Component, Clone)]
#[require(Step)]
pub(crate) struct CssStep;

#[derive(Component, Clone)]
#[require(Step)]
pub(crate) struct FlattenWebStep;

#[derive(Component, Clone)]
#[require(Step)]
pub(crate) struct SimulatorStep;

#[derive(Component, Clone)]
#[require(Step)]
pub(crate) struct DoctorStep;

#[derive(Component, Clone)]
#[require(Step)]
pub(crate) struct SetupHooksStep;

#[derive(Component, Clone)]
#[require(Step)]
pub(crate) struct SetupHealthStep {
    pub platform: String,
    pub profile: String,
    pub worktree: PathBuf,
    pub branch: Option<String>,
    pub switched_worktree: bool,
}

#[derive(Component, Clone)]
#[require(Step)]
pub struct ScopeStep(pub Vec<OsString>);

#[derive(Component, Clone)]
#[require(Step)]
pub struct NativeInputsStep(pub Vec<OsString>);

#[derive(Component, Clone)]
#[require(Step)]
pub struct CompilerLintStep {
    pub fixtures: bool,
    pub arguments: Option<Vec<OsString>>,
}

#[derive(Component, Clone)]
#[require(Step)]
pub(crate) struct ConsumerStep(pub Vec<OsString>);

#[derive(Component, Clone)]
#[require(Step)]
pub(crate) struct ExampleStep {
    pub name: Option<String>,
    pub list: bool,
    pub headless: bool,
    pub forward: Vec<OsString>,
}

#[derive(Component, Clone)]
#[require(Step)]
pub(crate) struct ServeStep {
    pub platform: Option<String>,
    pub release: bool,
    pub forward: Vec<OsString>,
}

#[derive(Component, Clone)]
#[require(Step)]
pub struct BundleStep {
    pub platform: Option<String>,
    pub debug: bool,
}

#[derive(Component, Clone)]
#[require(Step)]
pub struct DemoCommandStep(pub CliInvocation);

#[derive(Component, Clone)]
#[require(Step)]
pub struct ScreenshotCommandStep(pub CliInvocation);

#[derive(Component, Clone)]
#[require(Step)]
pub struct InternalStep {
    pub task: String,
    pub arguments: Vec<OsString>,
}

#[derive(Component, Clone)]
pub(crate) struct ResolvedIdentity(pub String);

#[derive(Component, Clone)]
pub struct ProducedArtifacts(pub Vec<PathBuf>);

#[derive(Component, Clone)]
pub struct ConfiguredToolPath {
    pub key: &'static str,
    pub path: OsString,
}

#[derive(Component, Clone)]
pub(crate) struct MissingArtifact;
