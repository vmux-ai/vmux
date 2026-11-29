pub use publish::Publish;

use std::ffi::{OsStr, OsString};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use bevy_app::{App, PreUpdate, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use bevy_ecs::system::SystemParam;
use sha2::{Digest, Sha256};
use vmux_ecs::JobWake;
use vmux_ecs::{Operation, OperationState, Order};
use vmux_job::{JobOwner, JobPlugin, JobRequest, JobResult, JobSet};

use crate::driver::debug::{
    AcquireTarget, AcquiredLock, CaptureOutput, CleanupFlight, CleanupQueue, CloneExecutable,
    CopyFile, CreateDirectory, CreateTemporary, DirectoryEntries, Done, FileBytes, FileDigest,
    Flight, HashFile, HashInput, InspectPath, IoJob, IoValue, LinkPath, PathMetadata, PendingValue,
    ProbeOutput, ProbeProcess, ProcessValue, ReadDirectory, ReadFile, ReapRequest, RemoveDirectory,
    RemoveFile, RenamePath, RunProcess, SpawnProcess, Task, TemporaryValue, ToolOutput, WriteFile,
};
use crate::execution::Failure;
use crate::product::ProductMetadata;
use crate::repository::Checkout;
use crate::signals::Signals;
use crate::steps::{MissingArtifact, ResolvedExecutable, ResolvedIdentity};
use crate::{Completion, Settings};

mod publish;
mod readiness;
#[cfg(test)]
mod readiness_tests;
#[cfg(test)]
mod tests;

pub struct DebugPlugin;

impl bevy_app::Plugin for DebugPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<CleanupQueue>()
            .init_resource::<Inheritance>()
            .add_plugins((
                (
                    crate::cargo::CargoPlugin,
                    crate::compiler_lint::CompilerLintPlugin,
                    publish::PublishPlugin,
                    readiness::ReadinessPlugin,
                    IoPlugin::<CaptureOutput>::default(),
                    IoPlugin::<ProbeProcess>::default(),
                    IoPlugin::<HashInput>::default(),
                    IoPlugin::<RemoveDirectory>::default(),
                    IoPlugin::<CloneExecutable>::default(),
                    IoPlugin::<crate::driver::compiler_lint::Prepare>::default(),
                    IoPlugin::<crate::driver::compiler_lint::Read>::default(),
                ),
                IoPlugin::<SpawnProcess>::default(),
                IoPlugin::<RunProcess>::default(),
                IoPlugin::<ReadFile>::default(),
                IoPlugin::<HashFile>::default(),
                IoPlugin::<InspectPath>::default(),
                IoPlugin::<ReadDirectory>::default(),
                IoPlugin::<CreateDirectory>::default(),
                IoPlugin::<CopyFile>::default(),
                IoPlugin::<RemoveFile>::default(),
                IoPlugin::<LinkPath>::default(),
                IoPlugin::<WriteFile>::default(),
                IoPlugin::<RenamePath>::default(),
                IoPlugin::<CreateTemporary>::default(),
                IoPlugin::<AcquireTarget>::default(),
            ))
            .configure_sets(
                Update,
                (
                    Stage::Collect,
                    Stage::Decide,
                    Stage::Admit,
                    Stage::Submit,
                    Stage::Release,
                )
                    .chain()
                    .in_set(JobSet::Apply)
                    .after(crate::Stage::Execute),
            )
            .configure_sets(
                Update,
                (
                    DecideStage::Prepare,
                    DecideStage::Start,
                    DecideStage::Readiness,
                    DecideStage::Execute,
                    DecideStage::Wake,
                )
                    .chain()
                    .in_set(Stage::Decide),
            )
            .add_observer(accept::<Capacity>)
            .add_observer(accept::<Acquire>)
            .add_observer(accept::<Tool>)
            .add_observer(accept::<crate::cargo::Run>)
            .add_observer(accept::<crate::compiler_lint::Run>)
            .add_observer(accept::<IdentityRequest>)
            .add_observer(accept::<Clear>)
            .add_observer(accept::<Sign>)
            .add_observer(accept::<Bundle>)
            .add_observer(accept::<Publish>)
            .add_observer(accept::<Run>)
            .add_observer(accept::<Stop>)
            .add_observer(accept::<Compile>)
            .add_observer(accept::<Snapshot>)
            .add_observer(accept::<Invoke>)
            .add_observer(accept::<Signature>)
            .add_systems(PreUpdate, cancel)
            .add_systems(
                Update,
                (initialize, cancel).chain().in_set(DecideStage::Prepare),
            )
            .add_systems(
                Update,
                (
                    acquire,
                    tool,
                    (
                        identity_start,
                        identity_keychain,
                        identity_lookup,
                        create_certificate,
                        import_identity,
                        trust_identity,
                        identity_confirm,
                    )
                        .chain(),
                    capacity,
                    clear,
                    sign,
                    (
                        bundle_start,
                        bundle_branch,
                        bundle_plan,
                        bundle_directories,
                        configure_app,
                        copy_resources,
                        configure_service,
                        bundle_service,
                        bundle_wait,
                        bundle_desktop,
                    )
                        .chain(),
                    (
                        prepare_frontend,
                        serve,
                        run_start,
                        inspect_local,
                        inspect_package,
                        collect_local_entries,
                    )
                        .chain(),
                    stop,
                    (
                        read_signature_inputs,
                        hash_inputs,
                        inspect_cache,
                        write_stamp,
                        signature_cache,
                        prepare_signature,
                        copy_binary,
                        inspect_format,
                        sign_bundle,
                        signature_format,
                        signature_done,
                        signature_rpaths,
                        signature_libraries,
                        signature_bindings,
                    )
                        .chain(),
                    compile,
                    snapshot,
                    invoke,
                )
                    .chain()
                    .in_set(DecideStage::Start),
            )
            .add_systems(
                Update,
                (
                    run_select,
                    resolve_missing,
                    inspect_missing_branch,
                    report_missing,
                    run_verify,
                    run_execute,
                    finish_run,
                )
                    .chain()
                    .in_set(DecideStage::Execute),
            )
            .add_systems(Update, wake.in_set(DecideStage::Wake))
            .add_systems(Update, (admit, ApplyDeferred).chain().in_set(Stage::Admit))
            .add_systems(
                Update,
                (
                    release,
                    receive_cleanups,
                    reap,
                    collect_reaped,
                    released,
                    forget_cleanups,
                    finish,
                )
                    .chain()
                    .in_set(Stage::Release),
            );
    }
}

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Stage {
    Collect,
    Decide,
    Admit,
    Submit,
    Release,
}

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum DecideStage {
    Prepare,
    Start,
    Readiness,
    Execute,
    Wake,
}

struct IoPlugin<J: IoJob>(std::marker::PhantomData<fn() -> J>);

impl<J: IoJob> Default for IoPlugin<J> {
    fn default() -> Self {
        Self(std::marker::PhantomData)
    }
}

impl<J: IoJob> bevy_app::Plugin for IoPlugin<J> {
    fn build(&self, app: &mut App) {
        app.add_plugins(JobPlugin::<Task<J>>::default())
            .add_observer(queue::<J>)
            .add_systems(Update, collect::<J>.in_set(Stage::Collect))
            .add_systems(Update, submit::<J>.in_set(Stage::Submit));
    }
}

#[derive(Component, Default)]
pub(crate) struct Io;

#[derive(Component)]
struct Admitted;

#[derive(Component)]
struct Queued;

fn queue<J: IoJob>(added: On<Add, J>, mut commands: Commands) {
    commands.entity(added.entity).insert(Queued);
}

#[derive(Component, Default)]
#[require(crate::Step)]
pub(crate) struct Request;

#[derive(EntityEvent)]
pub struct Requested<T: Component> {
    pub entity: Entity,
    pub request: T,
}

#[derive(Component, Clone)]
#[require(Request, AcquirePhase)]
pub struct Acquire {
    pub inherit: bool,
}

#[derive(Component, Clone)]
#[require(Request, ToolPhase)]
pub struct Tool {
    pub program: OsString,
    pub arguments: Vec<OsString>,
}

#[derive(Component, Default, Clone, Copy, Debug, PartialEq, Eq)]
enum ToolPhase {
    #[default]
    Start,
    Done,
}

#[derive(Component, Default, Clone, Copy, Debug, PartialEq, Eq)]
enum AcquirePhase {
    #[default]
    Start,
    Wait,
    Done,
}

#[derive(Resource)]
struct Inheritance {
    owner: Option<u32>,
    root: Option<OsString>,
    target: Option<OsString>,
}

impl Default for Inheritance {
    fn default() -> Self {
        let owner = match std::env::var("VMUX_TARGET_LOCK_OWNER_PID") {
            Ok(value) => value.parse().ok(),
            Err(_) => None,
        };
        Self {
            owner,
            root: std::env::var_os("VMUX_BUILD_STORAGE_ROOT"),
            target: std::env::var_os("VMUX_TARGET_LOCK_TARGET"),
        }
    }
}

impl Inheritance {
    fn matches(&self, checkout: &Checkout) -> bool {
        let Some(owner) = self.owner else {
            return false;
        };
        owner != std::process::id()
            && self.root.as_deref() == Some(checkout.root.as_os_str())
            && self.target.as_deref() == Some(checkout.target.as_os_str())
            && Signals::alive(owner)
    }
}

#[derive(Component, Clone)]
#[require(Request, CapacityPhase)]
pub struct Capacity {
    pub minimum: u64,
}

#[derive(Component, Default, Clone, Copy, Debug, PartialEq, Eq)]
enum CapacityPhase {
    #[default]
    Start,
    Inspect,
    Read,
}

#[derive(Component, Clone)]
#[require(Request, IdentityPhase)]
pub struct IdentityRequest {
    pub print: bool,
}

#[derive(Component, Default, Clone, Copy, Debug, PartialEq, Eq)]
enum IdentityPhase {
    #[default]
    Start,
    Keychain,
    Lookup,
    Provision,
    Export,
    Trust,
    Confirm,
}

#[derive(Component, Clone)]
#[require(Request, ClearPhase)]
pub struct Clear;

#[derive(Component, Default, Clone, Copy, Debug, PartialEq, Eq)]
enum ClearPhase {
    #[default]
    Start,
    Inspect,
    Finish,
}

#[derive(Component, Clone)]
#[require(Request, SignPhase)]
pub struct Sign;

#[derive(Component, Default, Clone, Copy, Debug, PartialEq, Eq)]
enum SignPhase {
    #[default]
    Start,
    Waiting,
}

#[derive(Component, Clone)]
#[require(Request, BundlePhase)]
pub struct Bundle;

#[derive(Component, Default, Clone, Copy, Debug, PartialEq, Eq)]
enum BundlePhase {
    #[default]
    Start,
    Branch,
    Plan,
    Directories,
    AppPlist,
    Resources,
    ServicePlist,
    Service,
    ServiceWait,
    Desktop,
    Wait,
}

#[derive(Component, Clone)]
#[require(Request, RunPhase)]
pub struct Run {
    pub profile: String,
    pub platform: String,
    pub allow_build: bool,
}

impl Run {
    fn missing_message(&self, branch: &str, commit: Option<&str>) -> String {
        let revision = match commit {
            Some(commit) if commit != branch => format!("{branch} ({commit})"),
            _ => branch.to_owned(),
        };
        if self.profile == "dev" {
            format!("No completed dev app for branch {revision}; run vmux build {branch} first")
        } else {
            format!(
                "No completed {} app for branch {revision}; run vmux build {branch} -p {} first",
                self.profile, self.profile
            )
        }
    }

    fn matches_bundle_name(&self, product_name: &str, name: &str) -> bool {
        if self.profile == "dev" {
            return name == format!("{product_name} Dev.app");
        }
        if self.profile == "local" {
            let prefix = format!("{product_name} (");
            let Some(rest) = name.strip_prefix(&prefix) else {
                return false;
            };
            let Some(revision) = rest.strip_suffix(").app") else {
                return false;
            };
            return revision.len() == 7
                && revision
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
        }
        name == format!("{product_name}.app")
    }

    fn conflicting_running_app(
        &self,
        product_name: &str,
        target: &Path,
        ps_output: &str,
    ) -> Option<(u32, PathBuf)> {
        for line in ps_output.lines() {
            let trimmed = line.trim_start();
            let Some((pid_text, command)) = trimmed.split_once(char::is_whitespace) else {
                continue;
            };
            let Ok(pid) = pid_text.parse::<u32>() else {
                continue;
            };
            let command = command.trim_start();
            let marker = "/Contents/MacOS/vmux_desktop";
            let Some(index) = command.find(marker) else {
                continue;
            };
            let after = &command[index + marker.len()..];
            if !after.is_empty() && !after.starts_with(char::is_whitespace) {
                continue;
            }
            let running = PathBuf::from(&command[..index]);
            let Some(name) = running.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            if !self.matches_bundle_name(product_name, name) {
                continue;
            }
            if running != target {
                return Some((pid, running));
            }
        }
        None
    }
}

#[derive(Component, Default, Clone, Copy, Debug, PartialEq, Eq)]
enum RunPhase {
    #[default]
    Start,
    Inspect,
    ReadStamp,
    Inputs,
    Select,
    Missing,
    MissingBranch,
    MissingReport,
    Verify,
    Execute,
    Done,
}

#[derive(Component, Clone)]
#[require(Request, StopPhase)]
pub struct Stop;

#[derive(Component, Default, Clone, Copy, Debug, PartialEq, Eq)]
enum StopPhase {
    #[default]
    Start,
    Execute,
    Done,
}

#[derive(Component, Clone)]
#[require(Request, CompilePhase)]
pub struct Compile {
    pub package: String,
    pub binary: String,
    pub manifest: PathBuf,
}

#[derive(Component, Default, Clone, Copy, Debug, PartialEq, Eq)]
enum CompilePhase {
    #[default]
    Start,
    Done,
}

#[derive(Component, Clone)]
#[require(Request, SnapshotPhase)]
pub struct Snapshot {
    pub binary: String,
}

#[derive(Component, Default, Clone, Copy, Debug, PartialEq, Eq)]
enum SnapshotPhase {
    #[default]
    Start,
    Inspect,
    Copy,
    Check,
}

#[derive(Component, Clone)]
#[require(Request, InvokePhase)]
pub struct Invoke {
    pub arguments: Vec<OsString>,
}

#[derive(Component, Default, Clone, Copy, Debug, PartialEq, Eq)]
enum InvokePhase {
    #[default]
    Start,
    Done,
}

#[derive(Component, Clone)]
#[require(Request, SignaturePhase)]
pub struct Signature {
    pub path: PathBuf,
    pub binary: PathBuf,
    pub stamp: PathBuf,
    pub identifier: Option<String>,
    pub suffix: String,
}

impl Signature {
    fn entitlements(&self, checkout: &Checkout, product: &ProductMetadata) -> PathBuf {
        if self.path.file_name() == Some(OsStr::new("vmux_vm")) {
            return checkout
                .root
                .join("crates/util/vmux_vm/hypervisor.entitlements");
        }
        product.value("VMUX_HOST_DEV_ENTITLEMENTS").into()
    }
}

#[derive(Component, Default, Clone, Copy, Debug, PartialEq, Eq)]
enum SignaturePhase {
    #[default]
    Start,
    Inputs,
    InspectCache,
    Save,
    Cache,
    Prepare,
    Copy,
    InspectFormat,
    Sign,
    Format,
    Refresh,
    Record,
    Done,
    Rpaths,
    Libraries,
    Bindings,
}

#[derive(Component)]
pub struct Captured {
    pub root: Entity,
    pub attempt: u64,
}

#[derive(Component)]
pub struct Lease(pub Option<std::sync::Arc<crate::target_lock::TargetLock>>);

#[derive(Component, Clone, Copy)]
pub(crate) struct Root(Entity);

#[derive(Component, Clone, Copy)]
struct Owner(Entity);

#[derive(Component)]
pub(crate) struct Sequence(u32);

#[derive(SystemParam)]
pub(crate) struct IoWriter<'w, 's> {
    pub commands: Commands<'w, 's>,
}

impl IoWriter<'_, '_> {
    pub fn request<J: IoJob, R: bevy_ecs::bundle::Bundle>(
        &mut self,
        sequence: &mut Sequence,
        owner: Entity,
        previous: &mut Option<Entity>,
        job: J,
        role: R,
        optional: bool,
    ) {
        let mut child = self.commands.spawn((
            Operation::bundle("dx.debug.io").unwrap(),
            Io,
            job,
            role,
            Order(sequence.0),
            ChildOf(owner),
        ));
        sequence.0 += 1;
        if let Some(previous) = *previous {
            child.insert(After(previous));
        }
        if optional {
            child.insert(Optional);
        }
        *previous = Some(child.id());
    }
}

#[derive(Component)]
struct Submitted;

#[derive(Component)]
pub(crate) struct Complete;

#[derive(Component)]
struct Sent;

#[derive(Component)]
struct Released;

#[derive(Component)]
struct OutputsDropped;

#[derive(Component)]
struct CleanupWitness;

#[derive(Component)]
struct Reaping(vmux_job::blocking::BlockingTask<()>);

#[derive(Component, Clone)]
pub(crate) struct Failed(pub Failure);

#[derive(Component)]
struct After(Entity);

#[derive(Component)]
struct Optional;

#[derive(Component)]
struct CapacitySlot;

#[derive(Component)]
struct KeychainSlot;

#[derive(Component)]
struct IdentitiesSlot;

#[derive(Component)]
struct TemporarySlot;

#[derive(Component)]
struct PasswordSlot;

#[derive(Component)]
struct PartitionSlot;

#[derive(Component)]
struct ManifestSlot;

#[derive(Component)]
struct BranchSlot;

#[derive(Component)]
struct CommitSlot;

#[derive(Component)]
struct ProcessSlot;

#[derive(Component)]
struct StdlibSlot;

#[derive(Component)]
struct RpathsSlot;

#[derive(Component)]
struct LibrariesSlot;

#[derive(Component)]
struct StampSlot;

#[derive(Component)]
struct BinarySlot;

#[derive(Component)]
struct PathSlot;

#[derive(Component)]
struct DirectorySlot;

#[derive(Component)]
struct EntriesSlot;

#[derive(Component)]
struct SignatureSlot;

#[derive(Component)]
struct FormatSlot;

#[derive(Component)]
struct EntitlementsSlot;

#[derive(Component)]
#[relationship(relationship_target = InputReads)]
struct ForInput(Entity);

#[derive(Component, Default)]
#[relationship_target(relationship = ForInput)]
struct InputReads(Vec<Entity>);

#[derive(Component)]
#[relationship(relationship_target = LibraryReads)]
struct ForLibrary(Entity);

#[derive(Component, Default)]
#[relationship_target(relationship = ForLibrary)]
struct LibraryReads(Vec<Entity>);

#[derive(Component)]
struct Input(PathBuf);

#[derive(Component)]
struct Expected(String);

#[derive(Component)]
struct Consumed(String);

#[derive(Component)]
struct Identity(String);

#[derive(Component)]
struct Keychain(OsString);

#[derive(Component)]
struct Sources;

#[derive(Component)]
struct CopyFrom(PathBuf);

#[derive(Component)]
struct Copied;

#[derive(Component)]
struct Linking(PathBuf);

#[derive(Component)]
struct Rpath(PathBuf);

#[derive(Component)]
struct Binding {
    original: String,
    replacement: String,
}

#[derive(Component)]
struct Target(PathBuf);

#[derive(Component)]
struct File(PathBuf);

#[derive(Component)]
struct Draft;

#[derive(Component)]
struct Destination(Entity);

#[derive(Component)]
struct Version(String);

#[derive(SystemParam)]
struct Layouts<'w, 's> {
    destinations: Query<'w, 's, &'static Destination>,
    drafts: Query<'w, 's, (&'static Layout, &'static Name, &'static Version), With<Draft>>,
}

impl Layouts<'_, '_> {
    fn get(&self, owner: Entity) -> Option<(&Layout, &Name, &Version)> {
        let Ok(destination) = self.destinations.get(owner) else {
            return None;
        };
        let Ok(draft) = self.drafts.get(destination.0) else {
            return None;
        };
        Some(draft)
    }
}

#[derive(Component)]
struct Layout {
    app: PathBuf,
    service: PathBuf,
    binary: PathBuf,
    plist: PathBuf,
}

type NativeResults<'w, 's> = Query<
    'w,
    's,
    (
        EntityRef<'static>,
        &'static Order,
        &'static ChildOf,
        &'static OperationState,
    ),
    (
        With<Io>,
        Or<(
            With<crate::cargo::Slot>,
            Or<(
                With<CapacitySlot>,
                With<KeychainSlot>,
                With<IdentitiesSlot>,
                With<TemporarySlot>,
                With<PasswordSlot>,
                With<PartitionSlot>,
                With<ManifestSlot>,
                With<BranchSlot>,
                With<CommitSlot>,
                With<ProcessSlot>,
                With<StdlibSlot>,
                With<RpathsSlot>,
            )>,
            Or<(
                With<LibrariesSlot>,
                With<StampSlot>,
                With<BinarySlot>,
                With<PathSlot>,
                With<DirectorySlot>,
                With<EntriesSlot>,
                With<SignatureSlot>,
                With<FormatSlot>,
                With<EntitlementsSlot>,
                With<ForInput>,
                With<ForLibrary>,
            )>,
        )>,
        Or<(
            With<ProbeOutput>,
            With<ToolOutput>,
            With<FileBytes>,
            With<FileDigest>,
            With<PathMetadata>,
            With<DirectoryEntries>,
            With<TemporaryValue>,
            With<ProcessValue>,
            With<PendingValue>,
            With<Done>,
        )>,
    ),
>;

#[derive(SystemParam)]
pub(crate) struct Facts<'w, 's> {
    values: NativeResults<'w, 's>,
    states: Query<'w, 's, (&'static OperationState, &'static ChildOf), With<Io>>,
}

type ScopedRequests<'w, 's> = Query<
    'w,
    's,
    (
        &'static Root,
        &'static Owner,
        &'static ChildOf,
        Option<&'static Failed>,
        Option<&'static Captured>,
        Option<&'static crate::Attempt>,
    ),
    With<Request>,
>;

#[derive(SystemParam)]
struct Scope<'w, 's> {
    requests: ScopedRequests<'w, 's>,
    roots: Query<'w, 's, &'static OperationState, Without<Io>>,
}

impl Scope<'_, '_> {
    fn live(&self, mut entity: Entity) -> bool {
        if Signals::pending().is_some() {
            return false;
        }
        loop {
            let Ok((root, owner, parent, failure, captured, attempt)) = self.requests.get(entity)
            else {
                return false;
            };
            if failure.is_some() || owner.0 != parent.parent() {
                return false;
            }
            if let Some(captured) = captured
                && (captured.root != root.0
                    || captured.root != parent.parent()
                    || attempt.is_none_or(|current| current.0 != captured.attempt))
            {
                return false;
            }
            if owner.0 == root.0 {
                return captured.is_some()
                    && self
                        .roots
                        .get(root.0)
                        .is_ok_and(|state| *state == OperationState::Running);
            }
            entity = owner.0;
        }
    }
}

impl Facts<'_, '_> {
    pub fn get<T: Component, R: Component>(&self, owner: Entity) -> Option<&T> {
        let mut latest = None;
        for (entity, order, parent, state) in &self.values {
            if parent.parent() != owner
                || !entity.contains::<R>()
                || *state != OperationState::Succeeded
            {
                continue;
            }
            if latest.is_none_or(|(_, previous)| order.0 > previous) {
                latest = Some((entity, order.0));
            }
        }
        latest.and_then(|(entity, _)| entity.get::<T>())
    }

    fn text<R: Component>(&self, owner: Entity) -> Option<String> {
        if let Some(FileBytes(bytes)) = self.get::<FileBytes, R>(owner) {
            return std::str::from_utf8(bytes).ok().map(String::from);
        }
        if let Some(ToolOutput(output)) = self.get::<ToolOutput, R>(owner) {
            return std::str::from_utf8(&output.stdout).ok().map(String::from);
        }
        self.get::<FileDigest, R>(owner)
            .map(|digest| digest.0.clone())
    }

    fn command_output<R: Component>(&self, owner: Entity) -> Option<String> {
        self.get::<ToolOutput, R>(owner)
            .filter(|ToolOutput(output)| output.status.success())
            .and_then(|_| self.text::<R>(owner))
            .map(|text| text.trim().to_owned())
            .filter(|text| !text.is_empty())
    }

    fn related<T: Component, R: Relationship>(&self, owner: Entity, source: Entity) -> Option<&T> {
        let mut latest = None;
        for (entity, order, parent, state) in &self.values {
            if parent.parent() != owner || *state != OperationState::Succeeded {
                continue;
            }
            let Some(relationship) = entity.get::<R>() else {
                continue;
            };
            if relationship.get() != source {
                continue;
            }
            if latest.is_none_or(|(_, previous)| order.0 > previous) {
                latest = Some((entity, order.0));
            }
        }
        latest.and_then(|(entity, _)| entity.get::<T>())
    }

    fn digest(&self, owner: Entity, source: Entity) -> Option<String> {
        self.related::<FileDigest, ForInput>(owner, source)
            .map(|digest| digest.0.clone())
    }

    pub fn pending(&self, owner: Entity) -> bool {
        self.states.iter().any(|(state, parent)| {
            parent.parent() == owner
                && matches!(state, OperationState::Pending | OperationState::Running)
        })
    }
}

type CapacityRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Capacity,
        &'static Checkout,
        &'static Settings,
        &'static mut CapacityPhase,
        &'static mut Sequence,
    ),
    (With<Root>, Without<Io>, Without<Complete>, Without<Failed>),
>;

type IdentityRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static IdentityRequest,
        &'static Checkout,
        &'static Settings,
        &'static mut IdentityPhase,
        &'static mut Sequence,
    ),
    (With<Root>, Without<Io>, Without<Complete>, Without<Failed>),
>;

type ClearRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Clear,
        &'static Checkout,
        &'static Settings,
        &'static mut ClearPhase,
        &'static mut Sequence,
    ),
    (With<Root>, Without<Io>, Without<Complete>, Without<Failed>),
>;

type SignRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Sign,
        &'static Checkout,
        &'static Settings,
        &'static mut SignPhase,
        &'static mut Sequence,
    ),
    (With<Root>, Without<Io>, Without<Complete>, Without<Failed>),
>;

type BundleRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Bundle,
        &'static Checkout,
        &'static Settings,
        &'static mut BundlePhase,
        &'static mut Sequence,
    ),
    (With<Root>, Without<Io>, Without<Complete>, Without<Failed>),
>;

type RunRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Run,
        &'static Checkout,
        &'static Settings,
        &'static mut RunPhase,
        &'static mut Sequence,
    ),
    (With<Root>, Without<Io>, Without<Complete>, Without<Failed>),
>;

type StopRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Stop,
        &'static Checkout,
        &'static Settings,
        &'static mut StopPhase,
        &'static mut Sequence,
    ),
    (With<Root>, Without<Io>, Without<Complete>, Without<Failed>),
>;

type CompileRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Compile,
        &'static Checkout,
        &'static Settings,
        &'static mut CompilePhase,
        &'static mut Sequence,
    ),
    (With<Root>, Without<Io>, Without<Complete>, Without<Failed>),
>;

type SnapshotRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Snapshot,
        &'static Checkout,
        &'static mut SnapshotPhase,
        &'static mut Sequence,
    ),
    (With<Root>, Without<Io>, Without<Complete>, Without<Failed>),
>;

type InvokeRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Invoke,
        &'static Checkout,
        &'static Settings,
        &'static mut InvokePhase,
        &'static mut Sequence,
    ),
    (With<Root>, Without<Io>, Without<Complete>, Without<Failed>),
>;

type SignatureRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Signature,
        &'static Checkout,
        &'static Settings,
        &'static mut SignaturePhase,
        &'static mut Sequence,
    ),
    (With<Root>, Without<Io>, Without<Complete>, Without<Failed>),
>;

type Initializing<'w, 's> =
    Query<'w, 's, (Entity, &'static Captured), (With<Request>, Without<Root>)>;
type Canceling<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Root,
        &'static Owner,
        Option<&'static Failed>,
    ),
    (With<Request>, Without<Complete>),
>;
type Signatures<'w, 's> = Query<
    'w,
    's,
    (
        &'static ChildOf,
        Option<&'static Complete>,
        Option<&'static Failed>,
    ),
    With<Sources>,
>;
type Finishing<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Captured,
        Option<&'static Complete>,
        Option<&'static Failed>,
    ),
    (With<Request>, With<Released>, Without<Sent>),
>;

fn accept<T: Component + Clone>(
    request: On<Requested<T>>,
    requests: Query<(), With<Request>>,
    mut commands: Commands,
) {
    if requests.contains(request.entity) {
        return;
    }
    commands
        .entity(request.entity)
        .insert(request.request.clone());
}

fn initialize(requests: Initializing, mut commands: Commands) {
    for (entity, captured) in &requests {
        commands
            .entity(entity)
            .insert((Root(captured.root), Owner(captured.root), Sequence(0)));
    }
}

type Acquisitions<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Acquire,
        &'static Checkout,
        &'static mut AcquirePhase,
        &'static mut Sequence,
    ),
    (With<Root>, Without<Io>, Without<Complete>, Without<Failed>),
>;

fn acquire(
    mut requests: Acquisitions,
    inheritance: Res<Inheritance>,
    facts: Facts,
    locks: Query<(Entity, &AcquiredLock, &ChildOf)>,
    wake: Res<JobWake>,
    mut io: IoWriter,
) {
    for (entity, request, checkout, mut phase, mut sequence) in &mut requests {
        let previous = *phase;
        match *phase {
            AcquirePhase::Start => {
                if request.inherit && inheritance.matches(checkout) {
                    io.commands.entity(entity).insert(Complete);
                    continue;
                }
                io.request(
                    &mut sequence,
                    entity,
                    &mut None,
                    AcquireTarget {
                        root: checkout.root.clone(),
                        target: checkout.target.clone(),
                    },
                    (),
                    false,
                );
                *phase = AcquirePhase::Wait;
            }
            AcquirePhase::Wait => {
                if facts.pending(entity) {
                    continue;
                }
                for (receipt, lock, parent) in &locks {
                    if parent.parent() != entity {
                        continue;
                    }
                    io.commands
                        .entity(entity)
                        .insert(crate::Lease(lock.0.clone()));
                    io.commands.entity(receipt).remove::<AcquiredLock>();
                    *phase = AcquirePhase::Done;
                    break;
                }
            }
            AcquirePhase::Done => {
                io.commands.entity(entity).insert(Complete);
            }
        }
        if *phase != previous {
            wake.0.wake_by_ref();
        }
    }
}

type Tools<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Tool,
        &'static Checkout,
        &'static Settings,
        &'static mut ToolPhase,
        &'static mut Sequence,
    ),
    (With<Root>, Without<Io>, Without<Complete>, Without<Failed>),
>;

fn tool(mut requests: Tools, facts: Facts, mut io: IoWriter, wake: Res<JobWake>) {
    for (entity, request, checkout, settings, mut phase, mut sequence) in &mut requests {
        let previous = *phase;
        match *phase {
            ToolPhase::Start => {
                let key = match request.program.to_str() {
                    Some("cargo") => Some("CARGO_BIN"),
                    Some("dx") => Some("DX_BIN"),
                    _ => None,
                };
                let program = match key.and_then(|key| settings.0.get(key)) {
                    Some(program) => program.to_owned(),
                    None => request.program.clone(),
                };
                let cwd = if request.program == "dx"
                    && request
                        .arguments
                        .windows(2)
                        .any(|pair| pair[0] == "--platform" && pair[1] == "web")
                {
                    checkout.root.join("website")
                } else {
                    checkout.root.clone()
                };
                io.request(
                    &mut sequence,
                    entity,
                    &mut None,
                    RunProcess::new(&settings.0, &cwd, program, request.arguments.clone()),
                    (),
                    false,
                );
                *phase = ToolPhase::Done;
            }
            ToolPhase::Done => {
                if !facts.pending(entity) {
                    io.commands.entity(entity).insert(Complete);
                }
            }
        }
        if *phase != previous {
            wake.0.wake_by_ref();
        }
    }
}

type Receipts<'w, 's, J> = Query<
    'w,
    's,
    (
        Entity,
        &'static JobResult<Task<J>>,
        &'static JobOwner<Task<J>>,
        &'static ChildOf,
        Has<Optional>,
    ),
    Without<<J as IoJob>::Data>,
>;

fn collect<J: IoJob>(
    receipts: Receipts<J>,
    roots: Query<(Entity, &Root, Option<&Failed>), With<Request>>,
    states: Query<&OperationState, Without<Io>>,
    scope: Scope,
    mut commands: Commands,
) {
    for (entity, result, owner, parent, optional) in &receipts {
        let Ok((request, root, failed)) = roots.get(parent.parent()) else {
            continue;
        };
        if !scope.live(request)
            || !owner.accepts(Some(parent))
            || failed.is_some()
            || !states
                .get(root.0)
                .is_ok_and(|state| *state == OperationState::Running)
        {
            commands.entity(entity).insert(OperationState::Canceled);
            continue;
        }
        let report = match &result.0 {
            Ok(report) => report,
            Err(error) => {
                commands
                    .entity(request)
                    .insert(Failed(Failure::message(error.clone())));
                commands.entity(entity).insert(OperationState::Failed);
                continue;
            }
        };
        let value = match &report.result {
            Ok(value) => value,
            Err(error) => {
                commands.entity(request).insert(Failed(error.clone()));
                commands.entity(entity).insert(OperationState::Failed);
                continue;
            }
        };
        if let Err(error) = value.validate(optional) {
            commands.entity(request).insert(Failed(error));
            commands.entity(entity).insert(OperationState::Failed);
            continue;
        }
        commands
            .entity(entity)
            .insert((value.clone(), OperationState::Succeeded))
            .remove::<JobResult<Task<J>>>();
    }
}

fn cancel(
    requests: Canceling,
    roots: Query<&OperationState, Without<Io>>,
    owners: Query<&Failed, With<Request>>,
    scope: Scope,
    mut effects: Query<(&ChildOf, &mut OperationState), With<Io>>,
    mut commands: Commands,
) {
    for (entity, root, owner, failure) in &requests {
        let parent_failure = owners.get(owner.0).ok();
        if scope.live(entity)
            && roots
                .get(root.0)
                .is_ok_and(|state| *state == OperationState::Running)
            && failure.is_none()
            && parent_failure.is_none()
        {
            continue;
        }
        for (parent, mut state) in &mut effects {
            if parent.parent() == entity {
                *state = OperationState::Canceled;
            }
        }
        if failure.is_none() {
            let failure = match parent_failure {
                Some(failure) => failure.clone(),
                None if Signals::pending().is_some() => {
                    Failed(Failure::interrupted(Signals::pending().unwrap()))
                }
                None => Failed(Failure::message("Debug request owner is no longer active")),
            };
            commands.entity(entity).insert(failure);
        }
    }
}

fn identity_start(mut requests: IdentityRequests, facts: Facts, mut io: IoWriter) {
    for (entity, request, checkout, settings, mut phase, mut sequence) in &mut requests {
        if *phase != IdentityPhase::Start {
            continue;
        }

        let IdentityRequest { print } = request;
        if facts.pending(entity) {
            continue;
        }
        let environment = &settings.0;
        let mut previous = None;

        if environment.present("APPLE_SIGNING_IDENTITY") || !cfg!(target_os = "macos") {
            let identity = match environment.get("APPLE_SIGNING_IDENTITY") {
                Some(value) => match value.to_str() {
                    Some(value) => value.to_owned(),
                    None => {
                        io.commands
                            .entity(entity)
                            .insert(Failed(Failure::message("Invalid signing identity")));
                        continue;
                    }
                },
                None => String::new(),
            };
            if *print {
                println!("{identity}");
            }
            io.commands
                .entity(entity)
                .insert((Complete, ResolvedIdentity(identity)));
            continue;
        }
        let identity = environment
            .get("VMUX_LOCAL_SIGNING_IDENTITY")
            .unwrap_or(OsStr::new("Vmux Dev"));
        let Some(identity) = identity.to_str() else {
            io.commands
                .entity(entity)
                .insert(Failed(Failure::message("Invalid signing identity")));
            continue;
        };
        if identity.contains(['\r', '\n']) {
            io.commands.entity(entity).insert(Failed(Failure::message(
                "Signing identity must be a single line",
            )));
            continue;
        }
        io.commands.entity(entity).insert(Identity(identity.into()));
        if let Some(keychain) = environment.get("VMUX_LOCAL_CODESIGN_KEYCHAIN") {
            io.commands
                .entity(entity)
                .insert(Keychain(keychain.to_owned()));
        } else {
            io.request(
                &mut sequence,
                entity,
                &mut previous,
                CaptureOutput::new(
                    environment,
                    &checkout.root,
                    "security".into(),
                    ["default-keychain", "-d", "user"]
                        .map(OsString::from)
                        .into(),
                ),
                KeychainSlot,
                false,
            );
        }
        *phase = IdentityPhase::Keychain;
    }
}

fn identity_keychain(
    mut requests: IdentityRequests,
    facts: Facts,
    keychains: Query<&Keychain>,
    mut io: IoWriter,
) {
    for (entity, _request, checkout, settings, mut phase, mut sequence) in &mut requests {
        if *phase != IdentityPhase::Keychain {
            continue;
        }

        if facts.pending(entity) {
            continue;
        }
        let environment = &settings.0;
        let mut previous = None;

        let keychain = match keychains.get(entity) {
            Ok(keychain) => keychain.0.clone(),
            Err(_) => {
                let Some(value) = facts.text::<KeychainSlot>(entity) else {
                    continue;
                };
                let keychain = OsString::from(value.trim().trim_matches('"'));
                io.commands
                    .entity(entity)
                    .insert(Keychain(keychain.clone()));
                keychain
            }
        };
        if keychain.is_empty() {
            io.commands
                .entity(entity)
                .insert(Failed(Failure::message("Default user keychain not found")));
            continue;
        }
        let mut arguments = ["find-identity", "-v", "-p", "codesigning"]
            .map(OsString::from)
            .to_vec();
        arguments.push(keychain);
        io.request(
            &mut sequence,
            entity,
            &mut previous,
            CaptureOutput::new(environment, &checkout.root, "security".into(), arguments),
            IdentitiesSlot,
            false,
        );
        *phase = IdentityPhase::Lookup;
    }
}

fn identity_lookup(
    mut requests: IdentityRequests,
    facts: Facts,
    identities: Query<&Identity>,
    mut io: IoWriter,
) {
    for (entity, request, checkout, settings, mut phase, mut sequence) in &mut requests {
        if *phase != IdentityPhase::Lookup {
            continue;
        }

        let IdentityRequest { print } = request;
        if facts.pending(entity) {
            continue;
        }
        let environment = &settings.0;
        let mut previous = None;

        let identity = identities.get(entity).unwrap();
        let Some(found) = facts.text::<IdentitiesSlot>(entity) else {
            continue;
        };
        if found.contains(&format!("\"{}\"", identity.0)) {
            if *print {
                println!("{}", identity.0);
            }
            io.commands
                .entity(entity)
                .insert((Complete, ResolvedIdentity(identity.0.clone())));
            continue;
        }
        io.request(
            &mut sequence,
            entity,
            &mut previous,
            CreateTemporary,
            TemporarySlot,
            false,
        );
        io.request(
            &mut sequence,
            entity,
            &mut previous,
            CaptureOutput::new(environment, &checkout.root, "uuidgen".into(), Vec::new()),
            PasswordSlot,
            false,
        );
        *phase = IdentityPhase::Provision;
    }
}

fn create_certificate(
    mut requests: IdentityRequests,
    facts: Facts,
    identities: Query<&Identity>,
    mut io: IoWriter,
) {
    for (entity, _request, checkout, settings, mut phase, mut sequence) in &mut requests {
        if *phase != IdentityPhase::Provision {
            continue;
        }

        if facts.pending(entity) {
            continue;
        }
        let environment = &settings.0;
        let mut previous = None;

        let identity = &identities.get(entity).unwrap().0;
        let Some(TemporaryValue(temporary)) = facts.get::<_, TemporarySlot>(entity) else {
            continue;
        };
        let config = temporary.path().join("openssl.cnf");
        let key = temporary.path().join("key.pem");
        let cert = temporary.path().join("cert.pem");
        let text = format!(
            "[req]\ndistinguished_name=req_distinguished_name\nx509_extensions=v3_codesign\nprompt=no\n[req_distinguished_name]\nCN={identity}\n[v3_codesign]\nbasicConstraints=critical,CA:false\nkeyUsage=critical,digitalSignature\nextendedKeyUsage=critical,codeSigning\nsubjectKeyIdentifier=hash\nauthorityKeyIdentifier=keyid:always\n"
        );
        io.request(
            &mut sequence,
            entity,
            &mut previous,
            WriteFile(config.clone(), text.into_bytes()),
            (),
            false,
        );
        let mut arguments = [
            "req", "-new", "-newkey", "rsa:2048", "-nodes", "-x509", "-days", "3650", "-sha256",
            "-config",
        ]
        .map(OsString::from)
        .to_vec();
        arguments.extend([
            config.into_os_string(),
            "-keyout".into(),
            key.clone().into_os_string(),
            "-out".into(),
            cert.clone().into_os_string(),
        ]);
        io.request(
            &mut sequence,
            entity,
            &mut previous,
            CaptureOutput::new(environment, &checkout.root, "openssl".into(), arguments),
            (),
            false,
        );
        *phase = IdentityPhase::Export;
    }
}

fn import_identity(
    mut requests: IdentityRequests,
    facts: Facts,
    keychains: Query<&Keychain>,
    mut io: IoWriter,
) {
    for (entity, _request, checkout, settings, mut phase, mut sequence) in &mut requests {
        if *phase != IdentityPhase::Export {
            continue;
        }

        if facts.pending(entity) {
            continue;
        }
        let environment = &settings.0;
        let mut previous = None;

        let keychain = &keychains.get(entity).unwrap().0;
        let Some(TemporaryValue(temporary)) = facts.get::<_, TemporarySlot>(entity) else {
            continue;
        };
        let Some(password) = facts.text::<PasswordSlot>(entity) else {
            continue;
        };
        let password = password.trim();
        let key = temporary.path().join("key.pem");
        let cert = temporary.path().join("cert.pem");
        let p12 = temporary.path().join("identity.p12");
        let arguments = vec![
            "pkcs12".into(),
            "-export".into(),
            "-out".into(),
            p12.clone().into_os_string(),
            "-inkey".into(),
            key.into_os_string(),
            "-in".into(),
            cert.clone().into_os_string(),
            "-passout".into(),
            format!("pass:{password}").into(),
            "-keypbe".into(),
            "PBE-SHA1-3DES".into(),
            "-certpbe".into(),
            "PBE-SHA1-3DES".into(),
            "-macalg".into(),
            "sha1".into(),
        ];
        io.request(
            &mut sequence,
            entity,
            &mut previous,
            CaptureOutput::new(environment, &checkout.root, "openssl".into(), arguments),
            (),
            false,
        );
        let arguments = vec![
            "import".into(),
            p12.into_os_string(),
            "-f".into(),
            "pkcs12".into(),
            "-k".into(),
            keychain.clone(),
            "-P".into(),
            password.into(),
            "-T".into(),
            "/usr/bin/codesign".into(),
        ];
        io.request(
            &mut sequence,
            entity,
            &mut previous,
            CaptureOutput::new(environment, &checkout.root, "security".into(), arguments),
            (),
            false,
        );
        *phase = IdentityPhase::Trust;
    }
}

fn trust_identity(
    mut requests: IdentityRequests,
    facts: Facts,
    identities: Query<&Identity>,
    keychains: Query<&Keychain>,
    mut io: IoWriter,
) {
    for (entity, _request, checkout, settings, mut phase, mut sequence) in &mut requests {
        if *phase != IdentityPhase::Trust {
            continue;
        }

        if facts.pending(entity) {
            continue;
        }
        let environment = &settings.0;
        let mut previous = None;

        let identity = &identities.get(entity).unwrap().0;
        let keychain = &keychains.get(entity).unwrap().0;
        let Some(TemporaryValue(temporary)) = facts.get::<_, TemporarySlot>(entity) else {
            continue;
        };
        let cert = temporary.path().join("cert.pem");
        let arguments = vec![
            "add-trusted-cert".into(),
            "-r".into(),
            "trustRoot".into(),
            "-p".into(),
            "codeSign".into(),
            "-k".into(),
            keychain.clone(),
            cert.into_os_string(),
        ];
        io.request(
            &mut sequence,
            entity,
            &mut previous,
            CaptureOutput::new(environment, &checkout.root, "security".into(), arguments),
            (),
            false,
        );
        let arguments = vec![
            "set-key-partition-list".into(),
            "-S".into(),
            "apple-tool:,apple:,codesign:".into(),
            "-s".into(),
            "-l".into(),
            identity.into(),
            keychain.clone(),
        ];
        io.request(
            &mut sequence,
            entity,
            &mut previous,
            CaptureOutput::new(environment, &checkout.root, "security".into(), arguments),
            PartitionSlot,
            true,
        );
        let arguments = vec![
            "find-identity".into(),
            "-v".into(),
            "-p".into(),
            "codesigning".into(),
            keychain.clone(),
        ];
        io.request(
            &mut sequence,
            entity,
            &mut previous,
            CaptureOutput::new(environment, &checkout.root, "security".into(), arguments),
            IdentitiesSlot,
            false,
        );
        *phase = IdentityPhase::Confirm;
    }
}

fn identity_confirm(
    mut requests: IdentityRequests,
    facts: Facts,
    identities: Query<&Identity>,
    mut io: IoWriter,
) {
    for (entity, request, _checkout, settings, phase, _sequence) in &mut requests {
        if *phase != IdentityPhase::Confirm {
            continue;
        }

        let IdentityRequest { print } = request;
        if facts.pending(entity) {
            continue;
        }
        let _environment = &settings.0;

        let identity = identities.get(entity).unwrap();
        let Some(found) = facts.text::<IdentitiesSlot>(entity) else {
            continue;
        };
        if !found.contains(&format!("\"{}\"", identity.0)) {
            io.commands.entity(entity).insert(Failed(Failure::message(
                "Created identity is not valid for codesigning",
            )));
            continue;
        }
        if let Some(ToolOutput(output)) = facts.get::<_, PartitionSlot>(entity)
            && !output.status.success()
        {
            eprintln!("codesign may request keychain access");
        }
        if *print {
            println!("{}", identity.0);
        }
        io.commands
            .entity(entity)
            .insert((Complete, ResolvedIdentity(identity.0.clone())));
    }
}

fn capacity(
    mut requests: CapacityRequests,
    facts: Facts,
    targets: Query<&Target>,
    mut io: IoWriter,
) {
    for (entity, request, checkout, settings, mut phase, mut sequence) in &mut requests {
        let Capacity { minimum } = request;
        if facts.pending(entity) {
            continue;
        }
        let mut previous = None;
        match *phase {
            CapacityPhase::Start => {
                io.commands
                    .entity(entity)
                    .insert(Target(checkout.target.clone()));
                *phase = CapacityPhase::Inspect;
                io.request(
                    &mut sequence,
                    entity,
                    &mut previous,
                    InspectPath(checkout.target.clone()),
                    PathSlot,
                    false,
                );
            }
            CapacityPhase::Inspect => {
                let Some(PathMetadata(metadata)) = facts.get::<_, PathSlot>(entity) else {
                    continue;
                };
                let Ok(target) = targets.get(entity) else {
                    continue;
                };
                if metadata.is_some() {
                    *phase = CapacityPhase::Read;
                    io.request(
                        &mut sequence,
                        entity,
                        &mut previous,
                        CaptureOutput::new(
                            &settings.0,
                            &checkout.root,
                            "df".into(),
                            vec!["-Pk".into(), target.0.clone().into_os_string()],
                        ),
                        CapacitySlot,
                        false,
                    );
                } else if let Some(parent) = target.0.parent() {
                    let parent = parent.to_owned();
                    io.commands.entity(entity).insert(Target(parent.clone()));
                    io.request(
                        &mut sequence,
                        entity,
                        &mut previous,
                        InspectPath(parent),
                        PathSlot,
                        false,
                    );
                } else {
                    io.commands
                        .entity(entity)
                        .insert(Failed(Failure::message("Cannot find target filesystem")));
                }
            }
            CapacityPhase::Read => {
                let Some(text) = facts.text::<CapacitySlot>(entity) else {
                    continue;
                };
                let free = match text.lines().nth(1) {
                    Some(line) => match line.split_whitespace().nth(3) {
                        Some(value) => match value.parse::<u64>() {
                            Ok(value) => value.checked_mul(1024),
                            Err(_) => None,
                        },
                        None => None,
                    },
                    None => None,
                };
                match free {
                    Some(free) if free >= *minimum => {
                        io.commands.entity(entity).insert(Complete);
                    }
                    Some(_) => {
                        io.commands.entity(entity).insert(Failed(Failure::message(format!(
                            "Insufficient build space: need {} GiB free; stop unused apps/builds and run vmux cache clean --apply",
                            *minimum as f64 / crate::policy::GIB as f64,
                        ))));
                    }
                    None => {
                        io.commands
                            .entity(entity)
                            .insert(Failed(Failure::message("Invalid filesystem capacity")));
                    }
                }
            }
        }
    }
}

fn clear(mut requests: ClearRequests, facts: Facts, mut io: IoWriter) {
    for (entity, _, checkout, settings, mut phase, mut sequence) in &mut requests {
        if facts.pending(entity) {
            continue;
        }
        let mut previous = None;
        match *phase {
            ClearPhase::Start => {
                let product = match settings.0.product(&checkout.root) {
                    Ok(product) => product,
                    Err(error) => {
                        io.commands
                            .entity(entity)
                            .insert(Failed(Failure::message(error.to_string())));
                        continue;
                    }
                };
                let debug = checkout.directory("debug");
                io.request(
                    &mut sequence,
                    entity,
                    &mut previous,
                    CreateDirectory(debug.clone()),
                    (),
                    false,
                );
                io.request(
                    &mut sequence,
                    entity,
                    &mut previous,
                    InspectPath(debug.join(".vmux-dev-ready")),
                    StampSlot,
                    false,
                );
                let alias = checkout
                    .directory("release")
                    .join(format!("{} Dev.app", product.value("VMUX_HOST_NAME")));
                io.request(
                    &mut sequence,
                    entity,
                    &mut previous,
                    InspectPath(alias),
                    PathSlot,
                    false,
                );
                *phase = ClearPhase::Inspect;
            }
            ClearPhase::Inspect => {
                let product = match settings.0.product(&checkout.root) {
                    Ok(product) => product,
                    Err(error) => {
                        io.commands
                            .entity(entity)
                            .insert(Failed(Failure::message(error.to_string())));
                        continue;
                    }
                };
                if let Some(PathMetadata(Some(_))) = facts.get::<_, StampSlot>(entity) {
                    io.request(
                        &mut sequence,
                        entity,
                        &mut previous,
                        RemoveFile(checkout.directory("debug").join(".vmux-dev-ready")),
                        (),
                        false,
                    );
                }
                if let Some(PathMetadata(Some(metadata))) = facts.get::<_, PathSlot>(entity)
                    && metadata.file_type().is_symlink()
                {
                    io.request(
                        &mut sequence,
                        entity,
                        &mut previous,
                        RemoveFile(
                            checkout
                                .directory("release")
                                .join(format!("{} Dev.app", product.value("VMUX_HOST_NAME"))),
                        ),
                        (),
                        false,
                    );
                }
                *phase = ClearPhase::Finish;
            }
            ClearPhase::Finish => {
                io.commands.entity(entity).insert(Complete);
            }
        }
    }
}

fn sign(
    mut requests: SignRequests,
    roots: Query<&Root>,
    children: Signatures,
    mut commands: Commands,
) {
    for (entity, _, checkout, settings, mut phase, _) in &mut requests {
        if *phase == SignPhase::Start {
            let product = match settings.0.product(&checkout.root) {
                Ok(product) => product,
                Err(error) => {
                    commands
                        .entity(entity)
                        .insert(Failed(Failure::message(error.to_string())));
                    continue;
                }
            };
            let framework = match settings.0.get("CEF_FRAMEWORK_DIR") {
                Some(path) => PathBuf::from(path),
                None => match settings.0.get("HOME") {
                    Some(path) => PathBuf::from(path)
                        .join(".local/share/Chromium Embedded Framework.framework"),
                    None => {
                        commands
                            .entity(entity)
                            .insert(Failed(Failure::message("Missing HOME")));
                        continue;
                    }
                },
            };
            for (path, identifier) in [
                (
                    framework.join("Libraries/bevy_cef_debug_render_process"),
                    format!(
                        "{}.dev.helper.bevy-cef-debug-render-process",
                        product.value("VMUX_HOST_BUNDLE_ID")
                    ),
                ),
                (
                    checkout.directory("debug").join("vmux_desktop"),
                    format!("{}.dev", product.value("VMUX_HOST_BUNDLE_ID")),
                ),
                (
                    checkout.directory("debug").join("vmux_vm"),
                    format!("{}.dev.vm", product.value("VMUX_HOST_NAMESPACE")),
                ),
            ] {
                let signature = commands
                    .spawn((
                        Signature {
                            path: path.clone(),
                            binary: path.clone(),
                            stamp: path.with_extension("dev-signed"),
                            identifier: Some(identifier.clone()),
                            suffix: format!("\n{identifier}"),
                        },
                        checkout.clone(),
                        settings.clone(),
                        Root(roots.get(entity).unwrap().0),
                        SignaturePhase::Start,
                        Sequence(0),
                        Sources,
                        Owner(entity),
                        ChildOf(entity),
                    ))
                    .id();
                if path.file_name() == Some(OsStr::new("vmux_vm")) {
                    commands.spawn((
                        Input(
                            checkout
                                .root
                                .join("crates/util/vmux_vm/hypervisor.entitlements"),
                        ),
                        Order(1),
                        ChildOf(signature),
                    ));
                }
                commands.spawn((Input(path), Order(0), ChildOf(signature)));
            }
            *phase = SignPhase::Waiting;
        } else {
            let mut pending = false;
            for (parent, complete, failed) in &children {
                if parent.parent() != entity {
                    continue;
                }
                if let Some(failed) = failed {
                    commands.entity(entity).insert(failed.clone());
                    pending = true;
                    break;
                }
                pending |= complete.is_none();
            }
            if !pending {
                commands.entity(entity).insert(Complete);
            }
        }
    }
}

fn bundle_start(mut requests: BundleRequests, facts: Facts, wake: Res<JobWake>, mut io: IoWriter) {
    for (entity, _, checkout, settings, mut phase, mut sequence) in &mut requests {
        if !matches!(*phase, BundlePhase::Start) {
            continue;
        }

        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let _product = match settings.0.product(&checkout.root) {
            Ok(product) => product,
            Err(error) => {
                io.commands
                    .entity(entity)
                    .insert(Failed(Failure::message(error.to_string())));
                continue;
            }
        };
        let _debug = checkout.directory("debug");
        let mut previous = None;

        io.request(
            &mut sequence,
            entity,
            &mut previous,
            ReadFile(checkout.root.join("Cargo.toml")),
            ManifestSlot,
            false,
        );
        io.request(
            &mut sequence,
            entity,
            &mut previous,
            CaptureOutput::new(
                &settings.0,
                &checkout.root,
                "git".into(),
                ["symbolic-ref", "--quiet", "--short", "HEAD"]
                    .map(OsString::from)
                    .into(),
            ),
            BranchSlot,
            true,
        );
        *phase = BundlePhase::Branch;

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn bundle_branch(mut requests: BundleRequests, facts: Facts, wake: Res<JobWake>, mut io: IoWriter) {
    for (entity, _, checkout, settings, mut phase, mut sequence) in &mut requests {
        if !matches!(*phase, BundlePhase::Branch) {
            continue;
        }

        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let _product = match settings.0.product(&checkout.root) {
            Ok(product) => product,
            Err(error) => {
                io.commands
                    .entity(entity)
                    .insert(Failed(Failure::message(error.to_string())));
                continue;
            }
        };
        let _debug = checkout.directory("debug");
        let mut previous = None;

        let Some(ToolOutput(output)) = facts.get::<_, BranchSlot>(entity) else {
            continue;
        };
        let branch = facts.text::<BranchSlot>(entity).unwrap_or_default();
        if !output.status.success() || branch.trim().is_empty() {
            io.request(
                &mut sequence,
                entity,
                &mut previous,
                CaptureOutput::new(
                    &settings.0,
                    &checkout.root,
                    "git".into(),
                    ["rev-parse", "--short=7", "HEAD"]
                        .map(OsString::from)
                        .into(),
                ),
                CommitSlot,
                true,
            );
        }
        *phase = BundlePhase::Plan;

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn bundle_plan(mut requests: BundleRequests, facts: Facts, wake: Res<JobWake>, mut io: IoWriter) {
    for (entity, _, checkout, settings, mut phase, _sequence) in &mut requests {
        if !matches!(*phase, BundlePhase::Plan) {
            continue;
        }

        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let product = match settings.0.product(&checkout.root) {
            Ok(product) => product,
            Err(error) => {
                io.commands
                    .entity(entity)
                    .insert(Failed(Failure::message(error.to_string())));
                continue;
            }
        };
        let debug = checkout.directory("debug");

        let Some(manifest) = facts.text::<ManifestSlot>(entity) else {
            continue;
        };
        let manifest: toml::Table = match manifest.parse() {
            Ok(manifest) => manifest,
            Err(error) => {
                io.commands
                    .entity(entity)
                    .insert(Failed(Failure::message(error.to_string())));
                continue;
            }
        };
        let Some(version) = manifest
            .get("workspace")
            .and_then(|value| value.get("package"))
            .and_then(|value| value.get("version"))
            .and_then(toml::Value::as_str)
        else {
            io.commands
                .entity(entity)
                .insert(Failed(Failure::message("Missing workspace version")));
            continue;
        };
        let branch = facts.text::<BranchSlot>(entity).unwrap_or_default();
        let commit = facts.text::<CommitSlot>(entity).unwrap_or_default();
        let source = if !branch.trim().is_empty() {
            branch.trim()
        } else if !commit.trim().is_empty() {
            commit.trim()
        } else {
            "unknown"
        };
        let title = format!("{} Dev ({source})", product.value("VMUX_HOST_NAME"));
        let app = debug.join(format!("{} Dev.app", product.value("VMUX_HOST_NAME")));
        let contents = app.join("Contents");
        let plist = contents.join("Info.plist");
        let service = contents
            .join("Library/LoginItems")
            .join(product.value("VMUX_HOST_SERVICE_BUNDLE"));
        let service_contents = service.join("Contents");

        let binary = service_contents
            .join("MacOS")
            .join(product.value("VMUX_HOST_SERVICE_NAME"));
        let draft = io
            .commands
            .spawn((
                Draft,
                Name::new(title),
                Version(version.to_owned()),
                Layout {
                    app,
                    service,
                    binary,
                    plist,
                },
                ChildOf(entity),
            ))
            .id();
        io.commands.entity(entity).insert(Destination(draft));
        *phase = BundlePhase::Directories;

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn bundle_directories(
    mut requests: BundleRequests,
    facts: Facts,
    layouts: Layouts,
    wake: Res<JobWake>,
    mut io: IoWriter,
) {
    for (entity, _, checkout, settings, mut phase, mut sequence) in &mut requests {
        if !matches!(*phase, BundlePhase::Directories) {
            continue;
        }

        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let _product = match settings.0.product(&checkout.root) {
            Ok(product) => product,
            Err(error) => {
                io.commands
                    .entity(entity)
                    .insert(Failed(Failure::message(error.to_string())));
                continue;
            }
        };
        let _debug = checkout.directory("debug");
        let mut previous = None;

        let (layout, _, _) = layouts.get(entity).unwrap();
        let contents = layout.app.join("Contents");
        let service_contents = layout.service.join("Contents");
        let plist = &layout.plist;
        for directory in [
            contents.join("MacOS"),
            contents.join("Resources"),
            contents.join("Frameworks"),
            service_contents.join("MacOS"),
        ] {
            io.request(
                &mut sequence,
                entity,
                &mut previous,
                CreateDirectory(directory),
                (),
                false,
            );
        }
        io.request(
            &mut sequence,
            entity,
            &mut previous,
            CopyFile(
                checkout.root.join("packaging/macos/Info.plist"),
                plist.clone(),
            ),
            (),
            false,
        );
        *phase = BundlePhase::AppPlist;

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn configure_app(
    mut requests: BundleRequests,
    facts: Facts,
    layouts: Layouts,
    wake: Res<JobWake>,
    mut io: IoWriter,
) {
    for (entity, _, checkout, settings, mut phase, mut sequence) in &mut requests {
        if !matches!(*phase, BundlePhase::AppPlist) {
            continue;
        }

        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let product = match settings.0.product(&checkout.root) {
            Ok(product) => product,
            Err(error) => {
                io.commands
                    .entity(entity)
                    .insert(Failed(Failure::message(error.to_string())));
                continue;
            }
        };
        let _debug = checkout.directory("debug");
        let mut previous = None;

        let (layout, name, version) = layouts.get(entity).unwrap();
        let plist = &layout.plist;
        let title = serde_json::to_string(name.as_str()).unwrap();
        let version = &version.0;
        let mut updates = vec![
            format!(
                "Set :CFBundleIdentifier {}.dev",
                product.value("VMUX_HOST_BUNDLE_ID")
            ),
            format!("Set :CFBundleDisplayName {title}"),
            format!("Set :CFBundleName {title}"),
            format!(
                "Merge {}",
                serde_json::to_string(product.value("VMUX_HOST_USAGE_DESCRIPTIONS")).unwrap()
            ),
            format!("Set :CFBundleShortVersionString {version}"),
            format!("Set :CFBundleVersion {version}"),
        ];
        for update in updates.drain(..) {
            io.request(
                &mut sequence,
                entity,
                &mut previous,
                CaptureOutput::new(
                    &settings.0,
                    &checkout.root,
                    settings
                        .0
                        .get("PLIST_BUDDY")
                        .unwrap_or(OsStr::new("/usr/libexec/PlistBuddy"))
                        .to_owned(),
                    vec!["-c".into(), update.into(), plist.as_os_str().into()],
                ),
                (),
                false,
            );
        }
        *phase = BundlePhase::Resources;

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn copy_resources(
    mut requests: BundleRequests,
    facts: Facts,
    layouts: Layouts,
    wake: Res<JobWake>,
    mut io: IoWriter,
) {
    for (entity, _, checkout, settings, mut phase, mut sequence) in &mut requests {
        if !matches!(*phase, BundlePhase::Resources) {
            continue;
        }

        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let product = match settings.0.product(&checkout.root) {
            Ok(product) => product,
            Err(error) => {
                io.commands
                    .entity(entity)
                    .insert(Failed(Failure::message(error.to_string())));
                continue;
            }
        };
        let debug = checkout.directory("debug");
        let mut previous = None;

        let (layout, _, _) = layouts.get(entity).unwrap();
        let contents = layout.app.join("Contents");
        io.request(
            &mut sequence,
            entity,
            &mut previous,
            CopyFile(
                product.value("VMUX_HOST_ICON").into(),
                contents.join("Resources/Vmux.icns"),
            ),
            (),
            false,
        );
        io.request(
            &mut sequence,
            entity,
            &mut previous,
            CopyFile(
                product.value("VMUX_HOST_TRAY_ICON").into(),
                contents.join("Resources/tray.png"),
            ),
            (),
            false,
        );
        io.request(
            &mut sequence,
            entity,
            &mut previous,
            CopyFile(debug.join("vmux"), contents.join("MacOS/vmux")),
            (),
            false,
        );
        io.request(
            &mut sequence,
            entity,
            &mut previous,
            CopyFile(debug.join("vmux_vm"), contents.join("MacOS/vmux_vm")),
            (),
            false,
        );
        *phase = BundlePhase::ServicePlist;

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn configure_service(
    mut requests: BundleRequests,
    facts: Facts,
    layouts: Layouts,
    wake: Res<JobWake>,
    mut io: IoWriter,
) {
    for (entity, _, checkout, settings, mut phase, mut sequence) in &mut requests {
        if !matches!(*phase, BundlePhase::ServicePlist) {
            continue;
        }

        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let product = match settings.0.product(&checkout.root) {
            Ok(product) => product,
            Err(error) => {
                io.commands
                    .entity(entity)
                    .insert(Failed(Failure::message(error.to_string())));
                continue;
            }
        };
        let _debug = checkout.directory("debug");
        let mut previous = None;

        let (layout, _, _) = layouts.get(entity).unwrap();
        let plist = &layout.plist;
        let service_plist = layout.service.join("Contents/Info.plist");
        io.request(
            &mut sequence,
            entity,
            &mut previous,
            CopyFile(plist.clone(), service_plist.clone()),
            (),
            false,
        );
        for key in ["CFBundleExecutable", "CFBundleName", "CFBundleDisplayName"] {
            let update = format!(
                "Set :{key} {}",
                serde_json::to_string(product.value("VMUX_HOST_SERVICE_NAME")).unwrap()
            );
            io.request(
                &mut sequence,
                entity,
                &mut previous,
                CaptureOutput::new(
                    &settings.0,
                    &checkout.root,
                    settings
                        .0
                        .get("PLIST_BUDDY")
                        .unwrap_or(OsStr::new("/usr/libexec/PlistBuddy"))
                        .to_owned(),
                    vec!["-c".into(), update.into(), service_plist.as_os_str().into()],
                ),
                (),
                false,
            );
        }
        for update in [
            format!(
                "Set :CFBundleIdentifier {}.dev",
                product.value("VMUX_HOST_SERVICE_ID")
            ),
            "Set :LSUIElement true".into(),
        ] {
            io.request(
                &mut sequence,
                entity,
                &mut previous,
                CaptureOutput::new(
                    &settings.0,
                    &checkout.root,
                    settings
                        .0
                        .get("PLIST_BUDDY")
                        .unwrap_or(OsStr::new("/usr/libexec/PlistBuddy"))
                        .to_owned(),
                    vec!["-c".into(), update.into(), service_plist.as_os_str().into()],
                ),
                (),
                false,
            );
        }
        *phase = BundlePhase::Service;

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn bundle_service(
    mut requests: BundleRequests,
    facts: Facts,
    roots: Query<&Root>,
    layouts: Layouts,
    wake: Res<JobWake>,
    mut io: IoWriter,
) {
    for (entity, _, checkout, settings, mut phase, _sequence) in &mut requests {
        if !matches!(*phase, BundlePhase::Service) {
            continue;
        }

        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let _product = match settings.0.product(&checkout.root) {
            Ok(product) => product,
            Err(error) => {
                io.commands
                    .entity(entity)
                    .insert(Failed(Failure::message(error.to_string())));
                continue;
            }
        };
        let debug = checkout.directory("debug");

        let (layout, _, _) = layouts.get(entity).unwrap();
        let signature = io
            .commands
            .spawn((
                Signature {
                    path: layout.service.clone(),
                    binary: layout.binary.clone(),
                    stamp: debug.join(".vmux-dev-service-signed"),
                    identifier: None,
                    suffix: String::new(),
                },
                CopyFrom(debug.join("vmux_service")),
                checkout.clone(),
                settings.clone(),
                Root(roots.get(entity).unwrap().0),
                SignaturePhase::Start,
                Sequence(0),
                Sources,
                Owner(entity),
                ChildOf(entity),
            ))
            .id();
        for (order, path) in [
            debug.join("vmux_service"),
            layout.service.join("Contents/Info.plist"),
        ]
        .into_iter()
        .enumerate()
        {
            io.commands
                .spawn((Input(path), Order(order as u32), ChildOf(signature)));
        }
        *phase = BundlePhase::ServiceWait;

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn bundle_wait(
    mut requests: BundleRequests,
    facts: Facts,
    signatures: Signatures,
    wake: Res<JobWake>,
    mut io: IoWriter,
) {
    for (entity, _, checkout, settings, mut phase, mut sequence) in &mut requests {
        if !matches!(*phase, BundlePhase::ServiceWait | BundlePhase::Wait) {
            continue;
        }

        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let _product = match settings.0.product(&checkout.root) {
            Ok(product) => product,
            Err(error) => {
                io.commands
                    .entity(entity)
                    .insert(Failed(Failure::message(error.to_string())));
                continue;
            }
        };
        let _debug = checkout.directory("debug");
        let mut previous = None;

        let mut pending = false;
        for (parent, complete, failed) in &signatures {
            if parent.parent() != entity {
                continue;
            }
            if let Some(failed) = failed {
                io.commands.entity(entity).insert(failed.clone());
                pending = true;
                break;
            }
            pending |= complete.is_none();
        }
        if pending {
            continue;
        }
        if *phase == BundlePhase::Wait {
            io.commands.entity(entity).insert(Complete);
            continue;
        }
        io.request(
            &mut sequence,
            entity,
            &mut previous,
            CaptureOutput::new(
                &settings.0,
                &checkout.root,
                settings
                    .0
                    .get("RUSTC")
                    .unwrap_or(OsStr::new("rustc"))
                    .to_owned(),
                ["--print", "target-libdir"].map(OsString::from).into(),
            ),
            StdlibSlot,
            false,
        );
        *phase = BundlePhase::Desktop;

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn bundle_desktop(
    mut requests: BundleRequests,
    facts: Facts,
    roots: Query<&Root>,
    layouts: Layouts,
    wake: Res<JobWake>,
    mut io: IoWriter,
) {
    for (entity, _, checkout, settings, mut phase, _sequence) in &mut requests {
        if !matches!(*phase, BundlePhase::Desktop) {
            continue;
        }

        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let _product = match settings.0.product(&checkout.root) {
            Ok(product) => product,
            Err(error) => {
                io.commands
                    .entity(entity)
                    .insert(Failed(Failure::message(error.to_string())));
                continue;
            }
        };
        let debug = checkout.directory("debug");

        let Some(stdlib) = facts.text::<StdlibSlot>(entity) else {
            continue;
        };
        let (layout, _, _) = layouts.get(entity).unwrap();
        let binary = layout.app.join("Contents/MacOS/vmux_desktop");
        let signature = io
            .commands
            .spawn((
                Signature {
                    path: layout.app.clone(),
                    binary,
                    stamp: debug.join(".vmux-dev-desktop-signed"),
                    identifier: None,
                    suffix: format!("\n{}\n{}", debug.join("deps").display(), stdlib.trim()),
                },
                CopyFrom(debug.join("vmux_desktop")),
                Linking(debug.join("deps")),
                checkout.clone(),
                settings.clone(),
                Root(roots.get(entity).unwrap().0),
                SignaturePhase::Start,
                Sequence(0),
                Sources,
                Owner(entity),
                ChildOf(entity),
            ))
            .id();
        for path in [debug.join("deps"), stdlib.trim().into()] {
            io.commands
                .spawn((Rpath(path), Order(0), ChildOf(signature)));
        }
        for (order, path) in [
            debug.join("vmux_desktop"),
            layout.app.join("Contents/MacOS/vmux"),
            layout.app.join("Contents/MacOS/vmux_vm"),
            layout.plist.clone(),
            layout.app.join("Contents/Resources/Vmux.icns"),
            debug.join(".vmux-dev-service-signed"),
        ]
        .into_iter()
        .enumerate()
        {
            io.commands
                .spawn((Input(path), Order(order as u32), ChildOf(signature)));
        }
        *phase = BundlePhase::Wait;

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn prepare_frontend(mut requests: RunRequests, facts: Facts, mut io: IoWriter) {
    for (entity, request, checkout, settings, mut phase, mut sequence) in &mut requests {
        let Run { platform, .. } = request;
        if platform == "desktop" || *phase != RunPhase::Start || facts.pending(entity) {
            continue;
        }
        let mut previous = None;
        if platform == "web" {
            let arguments = [
                "-i",
                "tailwind.input.css",
                "-o",
                "public/style.css",
                "--watch",
            ]
            .map(OsString::from)
            .to_vec();
            io.request(
                &mut sequence,
                entity,
                &mut previous,
                SpawnProcess::new(
                    &settings.0,
                    &checkout.root.join("website"),
                    settings
                        .0
                        .get("TAILWINDCSS_BIN")
                        .unwrap_or(OsStr::new("tailwindcss"))
                        .to_owned(),
                    arguments,
                ),
                (),
                false,
            );
        }
        *phase = RunPhase::Execute;
    }
}

fn serve(mut requests: RunRequests, facts: Facts, mut io: IoWriter) {
    for (entity, request, checkout, settings, mut phase, mut sequence) in &mut requests {
        let Run { platform, .. } = request;
        if platform == "desktop" || *phase != RunPhase::Execute || facts.pending(entity) {
            continue;
        }
        let mut previous = None;
        let cwd = if platform == "web" {
            checkout.root.join("website")
        } else {
            checkout.root.clone()
        };
        let arguments = if platform == "web" {
            vec!["serve".into(), "--platform".into(), "web".into()]
        } else {
            vec![
                "serve".into(),
                "-p".into(),
                "vmux_mobile".into(),
                format!("--{platform}").into(),
            ]
        };
        io.request(
            &mut sequence,
            entity,
            &mut previous,
            RunProcess::new(
                &settings.0,
                &cwd,
                settings
                    .0
                    .get("DX_BIN")
                    .unwrap_or(OsStr::new("dx"))
                    .to_owned(),
                arguments,
            ),
            (),
            false,
        );
        *phase = RunPhase::Done;
    }
}

fn finish_run(mut requests: RunRequests, facts: Facts, mut io: IoWriter) {
    for (entity, _, _, _, phase, _) in &mut requests {
        if *phase != RunPhase::Done || facts.pending(entity) {
            continue;
        }
        io.commands.entity(entity).insert(Complete);
    }
}

fn run_start(mut requests: RunRequests, facts: Facts, wake: Res<JobWake>, mut io: IoWriter) {
    for (entity, request, checkout, settings, mut phase, mut sequence) in &mut requests {
        if !matches!(*phase, RunPhase::Start) {
            continue;
        }

        let Run {
            profile, platform, ..
        } = request;
        if platform != "desktop" {
            continue;
        }
        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let mut previous = None;
        let product = match settings.0.product(&checkout.root) {
            Ok(product) => product,
            Err(error) => {
                io.commands
                    .entity(entity)
                    .insert(Failed(Failure::message(error.to_string())));
                continue;
            }
        };

        match profile.as_str() {
            "local" => {
                io.request(
                    &mut sequence,
                    entity,
                    &mut previous,
                    InspectPath(checkout.directory("release")),
                    DirectorySlot,
                    false,
                );
                io.request(
                    &mut sequence,
                    entity,
                    &mut previous,
                    CaptureOutput::new(
                        &settings.0,
                        &checkout.root,
                        "git".into(),
                        ["rev-parse", "--short=7", "HEAD"]
                            .map(OsString::from)
                            .into(),
                    ),
                    CommitSlot,
                    true,
                );
            }
            "dev" => {
                io.request(
                    &mut sequence,
                    entity,
                    &mut previous,
                    InspectPath(checkout.directory("debug").join(".vmux-dev-ready")),
                    PathSlot,
                    false,
                );
                io.request(
                    &mut sequence,
                    entity,
                    &mut previous,
                    CaptureOutput::new(
                        &settings.0,
                        &checkout.root,
                        "git".into(),
                        ["rev-parse", "--short=7", "HEAD"]
                            .map(OsString::from)
                            .into(),
                    ),
                    CommitSlot,
                    true,
                );
            }
            _ => {
                let target = checkout
                    .directory("release")
                    .join(format!("{}.app", product.value("VMUX_HOST_NAME")));
                io.request(
                    &mut sequence,
                    entity,
                    &mut previous,
                    InspectPath(target.clone()),
                    PathSlot,
                    false,
                );
                io.commands.entity(entity).insert(Target(target));
            }
        }
        *phase = RunPhase::Inspect;

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn inspect_local(mut requests: RunRequests, facts: Facts, wake: Res<JobWake>, mut io: IoWriter) {
    for (entity, request, checkout, settings, mut phase, mut sequence) in &mut requests {
        if !matches!(*phase, RunPhase::Inspect) {
            continue;
        }

        let Run {
            profile, platform, ..
        } = request;
        if platform != "desktop" || profile != "local" {
            continue;
        }
        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let mut previous = None;
        if let Err(error) = settings.0.product(&checkout.root) {
            io.commands
                .entity(entity)
                .insert(Failed(Failure::message(error.to_string())));
            continue;
        }

        match facts.get::<_, DirectorySlot>(entity) {
            Some(PathMetadata(None)) => {
                *phase = RunPhase::Missing;
                wake.0.wake_by_ref();
                continue;
            }
            Some(PathMetadata(Some(metadata))) if metadata.is_dir() => {}
            Some(PathMetadata(Some(_))) => {
                io.commands.entity(entity).insert(Failed(Failure::message(
                    "Local release target is not a directory",
                )));
                continue;
            }
            None => continue,
        }
        io.request(
            &mut sequence,
            entity,
            &mut previous,
            ReadDirectory(checkout.directory("release")),
            EntriesSlot,
            false,
        );
        *phase = RunPhase::Inputs;

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn inspect_package(mut requests: RunRequests, facts: Facts, wake: Res<JobWake>, mut io: IoWriter) {
    for (entity, request, checkout, settings, mut phase, _sequence) in &mut requests {
        if !matches!(*phase, RunPhase::Inspect) {
            continue;
        }

        let Run {
            profile, platform, ..
        } = request;
        if platform != "desktop" || !(profile != "local" && profile != "dev") {
            continue;
        }
        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        if let Err(error) = settings.0.product(&checkout.root) {
            io.commands
                .entity(entity)
                .insert(Failed(Failure::message(error.to_string())));
            continue;
        }

        match facts.get::<_, PathSlot>(entity) {
            Some(PathMetadata(None)) => {
                *phase = RunPhase::Missing;
                wake.0.wake_by_ref();
                continue;
            }
            Some(PathMetadata(Some(metadata))) if metadata.is_dir() => {}
            Some(PathMetadata(Some(_))) => {
                io.commands.entity(entity).insert(Failed(Failure::message(
                    "App bundle target is not a directory",
                )));
                continue;
            }
            None => continue,
        }
        *phase = RunPhase::Verify;

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn collect_local_entries(
    mut requests: RunRequests,
    facts: Facts,
    wake: Res<JobWake>,
    mut io: IoWriter,
) {
    for (entity, request, checkout, settings, mut phase, _sequence) in &mut requests {
        if !matches!(*phase, RunPhase::Inputs) {
            continue;
        }

        let Run {
            profile, platform, ..
        } = request;
        if platform != "desktop" || profile != "local" {
            continue;
        }
        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        if let Err(error) = settings.0.product(&checkout.root) {
            io.commands
                .entity(entity)
                .insert(Failed(Failure::message(error.to_string())));
            continue;
        }

        let Some(DirectoryEntries(snapshot)) = facts.get::<_, EntriesSlot>(entity) else {
            continue;
        };
        let mut failed = false;
        for (path, metadata) in snapshot {
            let modified = match metadata.modified() {
                Ok(modified) => modified,
                Err(error) => {
                    io.commands
                        .entity(entity)
                        .insert(Failed(Failure::message(error.to_string())));
                    failed = true;
                    break;
                }
            };
            io.commands.spawn((
                crate::local::Entry {
                    path: path.clone(),
                    modified,
                    directory: metadata.is_dir(),
                    symlink: metadata.file_type().is_symlink(),
                },
                ChildOf(entity),
            ));
        }
        if failed {
            continue;
        }
        *phase = RunPhase::Select;

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn run_select(
    mut requests: RunRequests,
    facts: Facts,
    entries: Query<(&crate::local::Entry, &ChildOf)>,
    wake: Res<JobWake>,
    mut io: IoWriter,
) {
    for (entity, request, checkout, settings, mut phase, _sequence) in &mut requests {
        if !matches!(*phase, RunPhase::Select) {
            continue;
        }

        let Run { platform, .. } = request;
        if platform != "desktop" {
            continue;
        }
        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let product = match settings.0.product(&checkout.root) {
            Ok(product) => product,
            Err(error) => {
                io.commands
                    .entity(entity)
                    .insert(Failed(Failure::message(error.to_string())));
                continue;
            }
        };

        let prefix = format!("{} (", product.value("VMUX_HOST_NAME"));
        let expected = facts
            .command_output::<CommitSlot>(entity)
            .map(|head| format!("{prefix}{head}).app"));
        let mut latest = None;
        for (entry, parent) in &entries {
            if parent.parent() != entity || !entry.directory || entry.symlink {
                continue;
            }
            let Some(name) = entry.path.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            if let Some(expected) = &expected {
                if name != expected {
                    continue;
                }
            } else if !name.starts_with(&prefix) || !name.ends_with(").app") {
                continue;
            }
            if latest
                .is_none_or(|previous: &crate::local::Entry| entry.modified > previous.modified)
            {
                latest = Some(entry);
            }
        }
        let Some(latest) = latest else {
            *phase = RunPhase::Missing;
            wake.0.wake_by_ref();
            continue;
        };
        io.commands
            .entity(entity)
            .insert(Target(latest.path.clone()));
        *phase = RunPhase::Verify;

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn resolve_missing(mut requests: RunRequests, facts: Facts, wake: Res<JobWake>, mut io: IoWriter) {
    for (entity, request, checkout, settings, mut phase, mut sequence) in &mut requests {
        if !matches!(*phase, RunPhase::Missing) || request.platform != "desktop" {
            continue;
        }
        if facts.pending(entity) {
            continue;
        }
        if request.allow_build {
            io.commands
                .entity(entity)
                .insert((Complete, MissingArtifact));
            continue;
        }
        let mut previous = None;
        io.request(
            &mut sequence,
            entity,
            &mut previous,
            CaptureOutput::new(
                &settings.0,
                &checkout.root,
                "git".into(),
                ["symbolic-ref", "--quiet", "--short", "HEAD"]
                    .map(OsString::from)
                    .into(),
            ),
            BranchSlot,
            true,
        );
        *phase = RunPhase::MissingBranch;
        wake.0.wake_by_ref();
    }
}

fn inspect_missing_branch(
    mut requests: RunRequests,
    facts: Facts,
    wake: Res<JobWake>,
    mut io: IoWriter,
) {
    for (entity, request, checkout, settings, mut phase, mut sequence) in &mut requests {
        if !matches!(*phase, RunPhase::MissingBranch) || request.platform != "desktop" {
            continue;
        }
        if facts.pending(entity) {
            continue;
        }
        let Some(ToolOutput(output)) = facts.get::<_, BranchSlot>(entity) else {
            continue;
        };
        let branch = facts.text::<BranchSlot>(entity).unwrap_or_default();
        if !output.status.success() || branch.trim().is_empty() {
            let mut previous = None;
            io.request(
                &mut sequence,
                entity,
                &mut previous,
                CaptureOutput::new(
                    &settings.0,
                    &checkout.root,
                    "git".into(),
                    ["rev-parse", "--short=7", "HEAD"]
                        .map(OsString::from)
                        .into(),
                ),
                CommitSlot,
                true,
            );
        }
        *phase = RunPhase::MissingReport;
        wake.0.wake_by_ref();
    }
}

fn report_missing(mut requests: RunRequests, facts: Facts, mut io: IoWriter) {
    for (entity, request, checkout, _, phase, _) in &mut requests {
        if !matches!(*phase, RunPhase::MissingReport) || request.platform != "desktop" {
            continue;
        }
        if facts.pending(entity) {
            continue;
        }
        let branch = facts.command_output::<BranchSlot>(entity);
        let commit = facts.command_output::<CommitSlot>(entity);
        let resolved = if let Some(branch) = branch {
            branch
        } else if let Some(commit) = &commit {
            commit.clone()
        } else {
            checkout
                .root
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("unknown")
                .to_owned()
        };
        io.commands.entity(entity).insert(Failed(Failure::message(
            request.missing_message(&resolved, commit.as_deref()),
        )));
    }
}

fn run_verify(
    mut requests: RunRequests,
    facts: Facts,
    scope: Scope,
    targets: Query<&Target>,
    wake: Res<JobWake>,
    mut io: IoWriter,
) {
    for (entity, request, checkout, settings, mut phase, mut sequence) in &mut requests {
        if !matches!(*phase, RunPhase::Verify) {
            continue;
        }

        let Run { platform, .. } = request;
        if platform != "desktop" {
            continue;
        }
        if facts.pending(entity) || !scope.live(entity) {
            continue;
        }
        let previous_phase = *phase;
        let mut previous = None;
        let _product = match settings.0.product(&checkout.root) {
            Ok(product) => product,
            Err(error) => {
                io.commands
                    .entity(entity)
                    .insert(Failed(Failure::message(error.to_string())));
                continue;
            }
        };

        let target = targets.get(entity).unwrap();
        io.request(
            &mut sequence,
            entity,
            &mut previous,
            CaptureOutput::new(
                &settings.0,
                &checkout.root,
                "codesign".into(),
                vec![
                    "--verify".into(),
                    "--strict".into(),
                    target.0.as_os_str().into(),
                ],
            ),
            (),
            false,
        );
        io.request(
            &mut sequence,
            entity,
            &mut previous,
            CaptureOutput::new(
                &settings.0,
                &checkout.root,
                "ps".into(),
                vec!["-axo".into(), "pid=,args=".into()],
            ),
            ProcessSlot,
            true,
        );
        *phase = RunPhase::Execute;

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn run_execute(
    mut requests: RunRequests,
    facts: Facts,
    scope: Scope,
    targets: Query<&Target>,
    wake: Res<JobWake>,
    mut io: IoWriter,
) {
    for (entity, request, checkout, settings, mut phase, mut sequence) in &mut requests {
        if !matches!(*phase, RunPhase::Execute) {
            continue;
        }

        let Run {
            profile, platform, ..
        } = request;
        if platform != "desktop" {
            continue;
        }
        if facts.pending(entity) || !scope.live(entity) {
            continue;
        }
        let previous_phase = *phase;
        let mut previous = None;
        let product = match settings.0.product(&checkout.root) {
            Ok(product) => product,
            Err(error) => {
                io.commands
                    .entity(entity)
                    .insert(Failed(Failure::message(error.to_string())));
                continue;
            }
        };

        let target = targets.get(entity).unwrap();
        if cfg!(target_os = "macos")
            && let Some(processes) = facts.command_output::<ProcessSlot>(entity)
            && let Some((pid, running)) = request.conflicting_running_app(
                product.value("VMUX_HOST_NAME"),
                &target.0,
                &processes,
            )
        {
            io.commands.entity(entity).insert(Failed(Failure::message(format!(
                "Another {} {} app is already running ({}, pid {pid}); quit it before launching {}",
                profile,
                product.value("VMUX_HOST_NAME"),
                running.display(),
                target.0.display()
            ))));
            continue;
        }
        let mut environment = settings.0.clone();
        let (program, arguments) = if cfg!(target_os = "macos") || profile != "dev" {
            let mut arguments = Vec::new();
            for key in [
                "VMUX_PROFILE",
                "VMUX_TEST",
                "VMUX_DATA_DIR",
                "VMUX_REMOTE_RELAY_URL",
                "VMUX_ACCOUNT_HOST",
                "VMUX_ACCOUNT_PORT",
                "VMUX_LOCAL_QUIC_FINGERPRINT",
                "VMUX_RELEASE_FLAGS_ENDPOINT",
                "VMUX_RELEASE_FLAGS_ENVIRONMENT",
                "VMUX_FEATURE_ADMIN_ENDPOINT",
                "VMUX_FEATURE_ADMIN_ENVIRONMENT",
                "VMUX_FEATURE_ADMIN_TOKEN",
            ] {
                if let Some(value) = environment.get(key) {
                    let mut argument = OsString::from(key);
                    argument.push("=");
                    argument.push(value);
                    arguments.extend(["--env".into(), argument]);
                }
            }
            arguments.push(target.0.as_os_str().into());
            (OsString::from("open"), arguments)
        } else {
            environment.remove("CEF_PATH");
            (target.0.as_os_str().to_owned(), Vec::new())
        };
        io.request(
            &mut sequence,
            entity,
            &mut previous,
            RunProcess::new(&environment, &checkout.root, program, arguments),
            (),
            false,
        );
        *phase = RunPhase::Done;

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn stop(mut requests: StopRequests, facts: Facts, wake: Res<JobWake>, mut io: IoWriter) {
    for (entity, _, checkout, settings, mut phase, mut sequence) in &mut requests {
        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let mut previous = None;
        match *phase {
            StopPhase::Start => {
                io.request(
                    &mut sequence,
                    entity,
                    &mut previous,
                    CaptureOutput::new(
                        &settings.0,
                        &checkout.root,
                        settings
                            .0
                            .get("RUSTC")
                            .unwrap_or(OsStr::new("rustc"))
                            .to_owned(),
                        ["--print", "target-libdir"].map(OsString::from).into(),
                    ),
                    StdlibSlot,
                    false,
                );
                *phase = StopPhase::Execute;
            }
            StopPhase::Execute => {
                let Some(stdlib) = facts.text::<StdlibSlot>(entity) else {
                    continue;
                };
                let debug = checkout.directory("debug");
                let mut environment = settings.0.clone();
                environment.remove("CEF_PATH");
                environment.set(
                    "DYLD_LIBRARY_PATH",
                    format!(
                        "{}:{}:{}",
                        stdlib.trim(),
                        debug.join("deps").display(),
                        settings
                            .0
                            .get("DYLD_LIBRARY_PATH")
                            .unwrap_or(OsStr::new(""))
                            .to_string_lossy()
                    ),
                );
                io.request(
                    &mut sequence,
                    entity,
                    &mut previous,
                    RunProcess::new(
                        &environment,
                        &checkout.root,
                        debug.join("vmux").into_os_string(),
                        ["service", "stop"].map(OsString::from).into(),
                    ),
                    (),
                    false,
                );
                *phase = StopPhase::Done;
            }
            StopPhase::Done => {
                io.commands.entity(entity).insert(Complete);
            }
        }

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

type SignatureLinks<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        Option<&'static Rpath>,
        Option<&'static Binding>,
        &'static Order,
        &'static ChildOf,
    ),
>;

#[derive(SystemParam)]
struct SignatureData<'w, 's> {
    inputs: Query<'w, 's, (Entity, &'static Input, &'static Order, &'static ChildOf)>,
    expected: Query<'w, 's, &'static Expected>,
    consumed: Query<'w, 's, &'static Consumed>,
    preparation: Query<
        'w,
        's,
        (
            Option<&'static CopyFrom>,
            Option<&'static Copied>,
            Option<&'static Linking>,
        ),
    >,
    links: SignatureLinks<'w, 's>,
}

fn read_signature_inputs(
    mut requests: SignatureRequests,
    facts: Facts,
    spec: SignatureData,
    wake: Res<JobWake>,
    mut io: IoWriter,
) {
    for (entity, request, checkout, settings, mut phase, mut sequence) in &mut requests {
        if !matches!(*phase, SignaturePhase::Start | SignaturePhase::Refresh) {
            continue;
        }

        let Signature { binary, stamp, .. } = request;
        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let product = match settings.0.product(&checkout.root) {
            Ok(product) => product,
            Err(error) => {
                io.commands
                    .entity(entity)
                    .insert(Failed(Failure::message(error.to_string())));
                continue;
            }
        };
        let mut previous = None;

        io.request(
            &mut sequence,
            entity,
            &mut previous,
            HashFile(product.value("VMUX_HOST_DEV_ENTITLEMENTS").into()),
            EntitlementsSlot,
            false,
        );
        let mut sources = spec
            .inputs
            .iter()
            .filter(|(_, _, _, parent)| parent.parent() == entity)
            .collect::<Vec<_>>();
        sources.sort_by_key(|(_, _, order, _)| order.0);
        for (source, input, _, _) in sources {
            io.request(
                &mut sequence,
                entity,
                &mut previous,
                HashFile(input.0.clone()),
                ForInput(source),
                false,
            );
        }
        if *phase == SignaturePhase::Start {
            io.request(
                &mut sequence,
                entity,
                &mut previous,
                InspectPath(stamp.clone()),
                StampSlot,
                false,
            );
            io.request(
                &mut sequence,
                entity,
                &mut previous,
                InspectPath(binary.clone()),
                BinarySlot,
                false,
            );
            *phase = SignaturePhase::Inputs;
        } else {
            io.request(
                &mut sequence,
                entity,
                &mut previous,
                HashFile(binary.clone()),
                BinarySlot,
                false,
            );
            *phase = SignaturePhase::Record;
        }

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn hash_inputs(
    mut requests: SignatureRequests,
    facts: Facts,
    spec: SignatureData,
    wake: Res<JobWake>,
    mut io: IoWriter,
) {
    for (entity, request, checkout, settings, mut phase, _sequence) in &mut requests {
        if !matches!(*phase, SignaturePhase::Inputs | SignaturePhase::Record) {
            continue;
        }

        let Signature { suffix, binary, .. } = request;
        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let _product = match settings.0.product(&checkout.root) {
            Ok(product) => product,
            Err(error) => {
                io.commands
                    .entity(entity)
                    .insert(Failed(Failure::message(error.to_string())));
                continue;
            }
        };

        let identity = match settings.0.required("APPLE_SIGNING_IDENTITY") {
            Ok(identity) => identity,
            Err(error) => {
                io.commands
                    .entity(entity)
                    .insert(Failed(Failure::message(error.to_string())));
                continue;
            }
        };
        let mut hash = Sha256::new();
        hash.update(identity.as_encoded_bytes());
        let Some(entitlements) = facts.text::<EntitlementsSlot>(entity) else {
            continue;
        };
        hash.update(entitlements.as_bytes());
        let mut external = hash.clone();
        let mut sources = spec
            .inputs
            .iter()
            .filter(|(_, _, _, parent)| parent.parent() == entity)
            .collect::<Vec<_>>();
        sources.sort_by_key(|(_, _, order, _)| order.0);
        let mut pending = false;
        for (source, input_path, _, _) in sources {
            let Some(input) = facts.digest(entity, source) else {
                pending = true;
                break;
            };
            hash.update(input.as_bytes());
            if input_path.0 != *binary {
                external.update(input.as_bytes());
            }
        }
        if pending {
            continue;
        }
        let value = format!("{:x}{suffix}", hash.finalize());
        let consumed = format!("{:x}{suffix}", external.finalize());
        if *phase == SignaturePhase::Record {
            if !spec
                .consumed
                .get(entity)
                .is_ok_and(|initial| initial.0 == consumed)
            {
                io.commands.entity(entity).insert(Failed(Failure::message(
                    "Signing inputs changed while the signature was prepared",
                )));
                continue;
            }
        } else {
            io.commands.entity(entity).insert(Consumed(consumed));
        }
        io.commands.entity(entity).insert(Expected(value.clone()));

        *phase = if *phase == SignaturePhase::Record {
            SignaturePhase::Save
        } else {
            SignaturePhase::InspectCache
        };

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn inspect_cache(
    mut requests: SignatureRequests,
    facts: Facts,
    wake: Res<JobWake>,
    mut io: IoWriter,
) {
    for (entity, request, checkout, settings, mut phase, mut sequence) in &mut requests {
        if !matches!(*phase, SignaturePhase::InspectCache) {
            continue;
        }

        let Signature {
            path,
            binary,
            stamp,
            ..
        } = request;
        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let _product = match settings.0.product(&checkout.root) {
            Ok(product) => product,
            Err(error) => {
                io.commands
                    .entity(entity)
                    .insert(Failed(Failure::message(error.to_string())));
                continue;
            }
        };
        let mut previous = None;
        let exists = matches!(facts.get::<_, StampSlot>(entity), Some(PathMetadata(Some(metadata))) if metadata.is_file())
            && matches!(facts.get::<_, BinarySlot>(entity), Some(PathMetadata(Some(metadata))) if metadata.is_file());
        if exists {
            io.request(
                &mut sequence,
                entity,
                &mut previous,
                ReadFile(stamp.clone()),
                StampSlot,
                false,
            );
            io.request(
                &mut sequence,
                entity,
                &mut previous,
                HashFile(binary.clone()),
                BinarySlot,
                false,
            );
            io.request(
                &mut sequence,
                entity,
                &mut previous,
                CaptureOutput::new(
                    &settings.0,
                    &checkout.root,
                    "codesign".into(),
                    vec![
                        "--verify".into(),
                        "--strict".into(),
                        path.as_os_str().into(),
                    ],
                ),
                SignatureSlot,
                true,
            );
            *phase = SignaturePhase::Cache;
        } else {
            *phase = SignaturePhase::Prepare;
        }

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn write_stamp(
    mut requests: SignatureRequests,
    facts: Facts,
    spec: SignatureData,
    wake: Res<JobWake>,
    mut io: IoWriter,
) {
    for (entity, request, checkout, settings, mut phase, mut sequence) in &mut requests {
        if !matches!(*phase, SignaturePhase::Save) {
            continue;
        }

        let Signature { stamp, .. } = request;
        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let _product = match settings.0.product(&checkout.root) {
            Ok(product) => product,
            Err(error) => {
                io.commands
                    .entity(entity)
                    .insert(Failed(Failure::message(error.to_string())));
                continue;
            }
        };
        let mut previous = None;

        let value = &spec.expected.get(entity).unwrap().0;
        let Some(checksum) = facts.text::<BinarySlot>(entity) else {
            continue;
        };
        let temporary = stamp.with_extension("tmp");
        io.request(
            &mut sequence,
            entity,
            &mut previous,
            WriteFile(
                temporary.clone(),
                format!("{value}\n{checksum}\n").into_bytes(),
            ),
            (),
            false,
        );
        io.request(
            &mut sequence,
            entity,
            &mut previous,
            RenamePath(temporary, stamp.clone()),
            (),
            false,
        );
        *phase = SignaturePhase::Done;

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn signature_cache(
    mut requests: SignatureRequests,
    facts: Facts,
    spec: SignatureData,
    wake: Res<JobWake>,
    mut io: IoWriter,
) {
    for (entity, _request, checkout, settings, mut phase, _sequence) in &mut requests {
        if !matches!(*phase, SignaturePhase::Cache) {
            continue;
        }

        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let _product = match settings.0.product(&checkout.root) {
            Ok(product) => product,
            Err(error) => {
                io.commands
                    .entity(entity)
                    .insert(Failed(Failure::message(error.to_string())));
                continue;
            }
        };

        let Some(actual) = facts.text::<StampSlot>(entity) else {
            continue;
        };
        let Some(checksum) = facts.text::<BinarySlot>(entity) else {
            continue;
        };
        let Some(ToolOutput(output)) = facts.get::<_, SignatureSlot>(entity) else {
            continue;
        };
        if actual == format!("{}\n{checksum}\n", spec.expected.get(entity).unwrap().0)
            && output.status.success()
        {
            io.commands.entity(entity).insert(Complete);
            continue;
        }
        *phase = SignaturePhase::Prepare;

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn prepare_signature(
    mut requests: SignatureRequests,
    facts: Facts,
    spec: SignatureData,
    wake: Res<JobWake>,
    mut io: IoWriter,
) {
    for (entity, request, checkout, settings, mut phase, _sequence) in &mut requests {
        if !matches!(*phase, SignaturePhase::Prepare) {
            continue;
        }

        let Signature { identifier, .. } = request;
        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let _product = match settings.0.product(&checkout.root) {
            Ok(product) => product,
            Err(error) => {
                io.commands
                    .entity(entity)
                    .insert(Failed(Failure::message(error.to_string())));
                continue;
            }
        };

        let (copy, copied, _) = spec.preparation.get(entity).unwrap();
        *phase = if copy.is_some() && copied.is_none() {
            SignaturePhase::Copy
        } else if identifier.is_some() {
            SignaturePhase::InspectFormat
        } else {
            SignaturePhase::Sign
        };

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn copy_binary(
    mut requests: SignatureRequests,
    facts: Facts,
    spec: SignatureData,
    wake: Res<JobWake>,
    mut io: IoWriter,
) {
    for (entity, request, checkout, settings, mut phase, mut sequence) in &mut requests {
        if !matches!(*phase, SignaturePhase::Copy) {
            continue;
        }

        let Signature { binary, .. } = request;
        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let _product = match settings.0.product(&checkout.root) {
            Ok(product) => product,
            Err(error) => {
                io.commands
                    .entity(entity)
                    .insert(Failed(Failure::message(error.to_string())));
                continue;
            }
        };
        let mut previous = None;

        let (copy, _, linking) = spec.preparation.get(entity).unwrap();
        let Some(copy) = copy else {
            *phase = SignaturePhase::Prepare;
            continue;
        };
        io.request(
            &mut sequence,
            entity,
            &mut previous,
            CreateDirectory(binary.parent().unwrap().to_owned()),
            (),
            false,
        );
        io.request(
            &mut sequence,
            entity,
            &mut previous,
            CopyFile(copy.0.clone(), binary.clone()),
            (),
            false,
        );
        io.commands.entity(entity).insert(Copied);
        if linking.is_some() {
            io.request(
                &mut sequence,
                entity,
                &mut previous,
                CaptureOutput::new(
                    &settings.0,
                    &checkout.root,
                    "otool".into(),
                    vec!["-l".into(), binary.as_os_str().into()],
                ),
                RpathsSlot,
                false,
            );
            io.request(
                &mut sequence,
                entity,
                &mut previous,
                CaptureOutput::new(
                    &settings.0,
                    &checkout.root,
                    "otool".into(),
                    vec!["-L".into(), binary.as_os_str().into()],
                ),
                LibrariesSlot,
                false,
            );
            *phase = SignaturePhase::Rpaths;
        } else {
            *phase = SignaturePhase::Prepare;
        }

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn inspect_format(
    mut requests: SignatureRequests,
    facts: Facts,
    wake: Res<JobWake>,
    mut io: IoWriter,
) {
    for (entity, request, checkout, settings, mut phase, mut sequence) in &mut requests {
        if !matches!(*phase, SignaturePhase::InspectFormat) {
            continue;
        }

        let Signature { binary, .. } = request;
        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let _product = match settings.0.product(&checkout.root) {
            Ok(product) => product,
            Err(error) => {
                io.commands
                    .entity(entity)
                    .insert(Failed(Failure::message(error.to_string())));
                continue;
            }
        };
        let mut previous = None;

        io.request(
            &mut sequence,
            entity,
            &mut previous,
            CaptureOutput::new(
                &settings.0,
                &checkout.root,
                "file".into(),
                vec![binary.as_os_str().into()],
            ),
            FormatSlot,
            false,
        );
        *phase = SignaturePhase::Format;

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn sign_bundle(
    mut requests: SignatureRequests,
    facts: Facts,
    wake: Res<JobWake>,
    mut io: IoWriter,
) {
    for (entity, request, checkout, settings, mut phase, mut sequence) in &mut requests {
        if !matches!(*phase, SignaturePhase::Sign) {
            continue;
        }

        let Signature { path, .. } = request;
        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let product = match settings.0.product(&checkout.root) {
            Ok(product) => product,
            Err(error) => {
                io.commands
                    .entity(entity)
                    .insert(Failed(Failure::message(error.to_string())));
                continue;
            }
        };
        let mut previous = None;
        let identity = match settings.0.required("APPLE_SIGNING_IDENTITY") {
            Ok(identity) => identity,
            Err(error) => {
                io.commands
                    .entity(entity)
                    .insert(Failed(Failure::message(error.to_string())));
                continue;
            }
        };
        let mut arguments = vec![
            "--force".into(),
            "--sign".into(),
            identity.to_owned(),
            "--options".into(),
            "runtime".into(),
            "--entitlements".into(),
            request.entitlements(checkout, &product).into_os_string(),
        ];
        if let Some(keychain) = settings.0.get("CODESIGN_KEYCHAIN") {
            arguments.extend(["--keychain".into(), keychain.to_owned()]);
        }
        arguments.push(path.as_os_str().into());
        io.request(
            &mut sequence,
            entity,
            &mut previous,
            CaptureOutput::new(&settings.0, &checkout.root, "codesign".into(), arguments),
            (),
            false,
        );
        io.request(
            &mut sequence,
            entity,
            &mut previous,
            CaptureOutput::new(
                &settings.0,
                &checkout.root,
                "codesign".into(),
                vec![
                    "--verify".into(),
                    "--strict".into(),
                    path.as_os_str().into(),
                ],
            ),
            (),
            false,
        );
        *phase = SignaturePhase::Refresh;

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn signature_format(
    mut requests: SignatureRequests,
    facts: Facts,
    wake: Res<JobWake>,
    mut io: IoWriter,
) {
    for (entity, request, checkout, settings, mut phase, mut sequence) in &mut requests {
        if !matches!(*phase, SignaturePhase::Format) {
            continue;
        }

        let Signature {
            path, identifier, ..
        } = request;
        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let product = match settings.0.product(&checkout.root) {
            Ok(product) => product,
            Err(error) => {
                io.commands
                    .entity(entity)
                    .insert(Failed(Failure::message(error.to_string())));
                continue;
            }
        };
        let mut previous = None;

        let Some(format) = facts.text::<FormatSlot>(entity) else {
            continue;
        };
        if !format.contains("Mach-O") {
            io.commands.entity(entity).insert(Failed(Failure::message(
                "Cannot sign a non-Mach-O development binary",
            )));
            continue;
        }
        let identity = match settings.0.required("APPLE_SIGNING_IDENTITY") {
            Ok(identity) => identity,
            Err(error) => {
                io.commands
                    .entity(entity)
                    .insert(Failed(Failure::message(error.to_string())));
                continue;
            }
        };
        let mut arguments = vec![
            "--force".into(),
            "--sign".into(),
            identity.to_owned(),
            "--options".into(),
            "runtime".into(),
            "--entitlements".into(),
            request.entitlements(checkout, &product).into_os_string(),
        ];
        if let Some(keychain) = settings.0.get("CODESIGN_KEYCHAIN") {
            arguments.extend(["--keychain".into(), keychain.to_owned()]);
        }
        arguments.extend([
            "--identifier".into(),
            identifier.as_ref().unwrap().as_str().into(),
            path.as_os_str().into(),
        ]);
        io.request(
            &mut sequence,
            entity,
            &mut previous,
            CaptureOutput::new(&settings.0, &checkout.root, "codesign".into(), arguments),
            (),
            false,
        );
        io.request(
            &mut sequence,
            entity,
            &mut previous,
            CaptureOutput::new(
                &settings.0,
                &checkout.root,
                "codesign".into(),
                vec![
                    "--verify".into(),
                    "--strict".into(),
                    path.as_os_str().into(),
                ],
            ),
            (),
            false,
        );
        *phase = SignaturePhase::Refresh;

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn signature_done(
    mut requests: SignatureRequests,
    facts: Facts,
    wake: Res<JobWake>,
    mut io: IoWriter,
) {
    for (entity, _request, checkout, settings, phase, _sequence) in &mut requests {
        if !matches!(*phase, SignaturePhase::Done) {
            continue;
        }

        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let _product = match settings.0.product(&checkout.root) {
            Ok(product) => product,
            Err(error) => {
                io.commands
                    .entity(entity)
                    .insert(Failed(Failure::message(error.to_string())));
                continue;
            }
        };

        io.commands.entity(entity).insert(Complete);

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn signature_rpaths(
    mut requests: SignatureRequests,
    facts: Facts,
    spec: SignatureData,
    wake: Res<JobWake>,
    mut io: IoWriter,
) {
    for (entity, request, checkout, settings, mut phase, mut sequence) in &mut requests {
        if !matches!(*phase, SignaturePhase::Rpaths) {
            continue;
        }

        let Signature { binary, .. } = request;
        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let _product = match settings.0.product(&checkout.root) {
            Ok(product) => product,
            Err(error) => {
                io.commands
                    .entity(entity)
                    .insert(Failed(Failure::message(error.to_string())));
                continue;
            }
        };
        let mut previous = None;

        let Some(rpaths) = facts.text::<RpathsSlot>(entity) else {
            continue;
        };
        for (_, rpath, _, _, parent) in &spec.links {
            let Some(rpath) = rpath else {
                continue;
            };
            if parent.parent() != entity
                || rpaths.contains(&format!("path {} (", rpath.0.display()))
            {
                continue;
            }
            io.request(
                &mut sequence,
                entity,
                &mut previous,
                CaptureOutput::new(
                    &settings.0,
                    &checkout.root,
                    "install_name_tool".into(),
                    vec![
                        "-add_rpath".into(),
                        rpath.0.as_os_str().into(),
                        binary.as_os_str().into(),
                    ],
                ),
                (),
                false,
            );
        }
        *phase = SignaturePhase::Libraries;

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn signature_libraries(
    mut requests: SignatureRequests,
    facts: Facts,
    spec: SignatureData,
    wake: Res<JobWake>,
    mut io: IoWriter,
) {
    for (entity, _request, checkout, settings, mut phase, mut sequence) in &mut requests {
        if !matches!(*phase, SignaturePhase::Libraries) {
            continue;
        }

        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let _product = match settings.0.product(&checkout.root) {
            Ok(product) => product,
            Err(error) => {
                io.commands
                    .entity(entity)
                    .insert(Failed(Failure::message(error.to_string())));
                continue;
            }
        };
        let mut previous = None;

        let Some(libraries) = facts.text::<LibrariesSlot>(entity) else {
            continue;
        };
        let (_, _, linking) = spec.preparation.get(entity).unwrap();
        let directory = &linking.unwrap().0;
        let mut order = 0;
        for line in libraries.lines() {
            if !line.contains("libbevy_dylib") {
                continue;
            }
            let Some(original) = line.trim().split(" (compatibility").next() else {
                io.commands
                    .entity(entity)
                    .insert(Failed(Failure::message("Malformed library path")));
                break;
            };
            let Some(name) = Path::new(original).file_name() else {
                io.commands
                    .entity(entity)
                    .insert(Failed(Failure::message("Missing library name")));
                break;
            };
            let replacement = format!("@rpath/{}", name.to_string_lossy());
            let path = directory.join(name);
            let source = io
                .commands
                .spawn((
                    Binding {
                        original: original.into(),
                        replacement,
                    },
                    Order(order),
                    ChildOf(entity),
                ))
                .id();
            io.request(
                &mut sequence,
                entity,
                &mut previous,
                InspectPath(path),
                ForLibrary(source),
                false,
            );
            order += 1;
        }
        *phase = SignaturePhase::Bindings;

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn signature_bindings(
    mut requests: SignatureRequests,
    facts: Facts,
    spec: SignatureData,
    wake: Res<JobWake>,
    mut io: IoWriter,
) {
    for (entity, request, checkout, settings, mut phase, mut sequence) in &mut requests {
        if !matches!(*phase, SignaturePhase::Bindings) {
            continue;
        }

        let Signature { binary, .. } = request;
        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let _product = match settings.0.product(&checkout.root) {
            Ok(product) => product,
            Err(error) => {
                io.commands
                    .entity(entity)
                    .insert(Failed(Failure::message(error.to_string())));
                continue;
            }
        };
        let mut previous = None;

        for (source, _, binding, _, parent) in &spec.links {
            let Some(binding) = binding else {
                continue;
            };
            if parent.parent() != entity {
                continue;
            }
            if !matches!(facts.related::<PathMetadata, ForLibrary>(entity, source), Some(PathMetadata(Some(metadata))) if metadata.is_file())
            {
                io.commands
                    .entity(entity)
                    .insert(Failed(Failure::message("Missing shared Bevy library")));
                break;
            }
            if binding.original != binding.replacement {
                io.request(
                    &mut sequence,
                    entity,
                    &mut previous,
                    CaptureOutput::new(
                        &settings.0,
                        &checkout.root,
                        "install_name_tool".into(),
                        vec![
                            "-change".into(),
                            binding.original.as_str().into(),
                            binding.replacement.as_str().into(),
                            binary.as_os_str().into(),
                        ],
                    ),
                    (),
                    false,
                );
            }
        }
        *phase = SignaturePhase::Prepare;

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

type WakeChanges<'w, 's> = Query<
    'w,
    's,
    Entity,
    Or<(
        Changed<CapacityPhase>,
        Changed<IdentityPhase>,
        Changed<ClearPhase>,
        Changed<SignPhase>,
        Changed<BundlePhase>,
        Changed<publish::PublishPhase>,
        Changed<RunPhase>,
        Changed<StopPhase>,
        Changed<CompilePhase>,
        Changed<SnapshotPhase>,
        Changed<InvokePhase>,
        Changed<SignaturePhase>,
        Added<Complete>,
        Added<Failed>,
    )>,
>;

fn compile(mut requests: CompileRequests, facts: Facts, wake: Res<JobWake>, mut io: IoWriter) {
    for (entity, request, checkout, settings, mut phase, mut sequence) in &mut requests {
        let Compile {
            package,
            binary,
            manifest,
        } = request;
        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let mut previous = None;

        if *phase == CompilePhase::Start {
            let mut environment = settings.0.clone();
            environment.remove("CARGO_BUILD_TARGET");
            let arguments = vec![
                "build".into(),
                "--locked".into(),
                "--manifest-path".into(),
                manifest.as_os_str().into(),
                "-p".into(),
                package.as_str().into(),
                "--bin".into(),
                binary.as_str().into(),
                "--target".into(),
                env!("VMUX_DX_HOST_TARGET").into(),
                "--target-dir".into(),
                checkout.target.as_os_str().into(),
            ];
            io.request(
                &mut sequence,
                entity,
                &mut previous,
                RunProcess::new(&environment, &checkout.root, "cargo".into(), arguments),
                (),
                false,
            );
            *phase = CompilePhase::Done;
        } else {
            io.commands.entity(entity).insert(Complete);
        }

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn snapshot(mut requests: SnapshotRequests, facts: Facts, wake: Res<JobWake>, mut io: IoWriter) {
    for (entity, request, checkout, mut phase, mut sequence) in &mut requests {
        let Snapshot { binary } = request;
        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let mut previous = None;

        let source = checkout.directory("debug").join(binary);
        match *phase {
            SnapshotPhase::Start => {
                io.request(
                    &mut sequence,
                    entity,
                    &mut previous,
                    InspectPath(source),
                    PathSlot,
                    false,
                );
                *phase = SnapshotPhase::Inspect;
            }
            SnapshotPhase::Inspect => {
                let valid = matches!(facts.get::<_, PathSlot>(entity), Some(PathMetadata(Some(metadata))) if metadata.is_file() && metadata.len() <= 64 * 1024 * 1024 && metadata.permissions().mode() & 0o111 != 0);
                if !valid {
                    io.commands.entity(entity).insert(Failed(Failure::message(
                        "Workspace provider build produced no bounded executable",
                    )));
                    continue;
                }
                io.request(
                    &mut sequence,
                    entity,
                    &mut previous,
                    CreateTemporary,
                    TemporarySlot,
                    false,
                );
                *phase = SnapshotPhase::Copy;
            }
            SnapshotPhase::Copy => {
                let Some(TemporaryValue(temporary)) = facts.get::<_, TemporarySlot>(entity) else {
                    continue;
                };
                let path = temporary.path().join("provider");
                io.request(
                    &mut sequence,
                    entity,
                    &mut previous,
                    CloneExecutable(source, path.clone()),
                    (),
                    false,
                );
                io.request(
                    &mut sequence,
                    entity,
                    &mut previous,
                    InspectPath(path),
                    PathSlot,
                    false,
                );
                *phase = SnapshotPhase::Check;
            }
            SnapshotPhase::Check => {
                let valid = matches!(facts.get::<_, PathSlot>(entity), Some(PathMetadata(Some(metadata))) if metadata.is_file() && metadata.len() <= 64 * 1024 * 1024 && metadata.permissions().mode() & 0o111 != 0);
                if !valid {
                    io.commands.entity(entity).insert(Failed(Failure::message(
                        "Workspace executable snapshot is incomplete",
                    )));
                    continue;
                }
                let Some(TemporaryValue(temporary)) = facts.get::<_, TemporarySlot>(entity) else {
                    continue;
                };
                let executable = crate::driver::workspace::Executable::new(
                    temporary.path().join("provider"),
                    temporary.clone(),
                );
                io.commands
                    .entity(entity)
                    .insert((Complete, ResolvedExecutable(executable)));
            }
        }

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn invoke(mut requests: InvokeRequests, facts: Facts, wake: Res<JobWake>, mut io: IoWriter) {
    for (entity, request, checkout, settings, mut phase, mut sequence) in &mut requests {
        let Invoke { arguments } = request;
        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let mut previous = None;

        if *phase == InvokePhase::Start {
            let Some(program) = settings.0.get("VMUX_DX_PROVIDER_EXECUTABLE") else {
                io.commands.entity(entity).insert(Failed(Failure::message(
                    "Workspace executable snapshot is missing",
                )));
                continue;
            };
            let mut environment = settings.0.clone();
            environment.set("VMUX_DX_PROVIDER_CHILD", "1");
            io.request(
                &mut sequence,
                entity,
                &mut previous,
                RunProcess::new(
                    &environment,
                    &checkout.root,
                    program.to_owned(),
                    arguments.clone(),
                ),
                (),
                false,
            );
            *phase = InvokePhase::Done;
        } else {
            io.commands.entity(entity).insert(Complete);
        }

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn wake(changes: WakeChanges, wake: Res<JobWake>) {
    if !changes.is_empty() {
        wake.0.wake_by_ref();
    }
}

type Pending<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static ChildOf, Option<&'static After>),
    (
        With<Io>,
        With<Queued>,
        Without<Submitted>,
        Without<Admitted>,
    ),
>;

#[derive(SystemParam)]
struct Readiness<'w, 's> {
    active: Query<'w, 's, &'static OperationState, With<Io>>,
    owners: Query<'w, 's, (Option<&'static Failed>, Option<&'static Complete>), With<Request>>,
    states: Query<'w, 's, &'static OperationState>,
}

#[derive(SystemParam)]
struct Loans<'w, 's> {
    leases: Query<'w, 's, &'static Lease>,
    temporary: Query<'w, 's, (&'static TemporaryValue, &'static ChildOf)>,
}

fn admit(pending: Pending, readiness: Readiness, scope: Scope, mut commands: Commands) {
    if readiness
        .active
        .iter()
        .any(|state| *state == OperationState::Running)
    {
        return;
    }
    for (entity, parent, predecessor) in &pending {
        let Ok((failed, complete)) = readiness.owners.get(parent.parent()) else {
            continue;
        };
        if !scope.live(parent.parent()) || failed.is_some() || complete.is_some() {
            continue;
        }
        if predecessor.is_some_and(|previous| {
            !readiness
                .states
                .get(previous.0)
                .is_ok_and(|state| *state == OperationState::Succeeded)
        }) {
            continue;
        }
        commands
            .entity(entity)
            .insert((Admitted, OperationState::Running));
        break;
    }
}

type Accepted<'w, 's, J> = Query<
    'w,
    's,
    (Entity, &'static J, &'static ChildOf),
    (With<Io>, With<Admitted>, Without<Submitted>),
>;

fn submit<J: IoJob>(
    pending: Accepted<J>,
    scope: Scope,
    loans: Loans,
    wake: Res<JobWake>,
    cleanup: Res<CleanupQueue>,
    mut commands: Commands,
) {
    for (entity, job, parent) in &pending {
        if !scope.live(parent.parent()) {
            continue;
        }
        let mut current = parent.parent();
        let mut target = None;
        let mut temporary = Vec::new();
        loop {
            if let Ok(lease) = loans.leases.get(current) {
                target = lease.0.clone();
            }
            for (directory, owner) in &loans.temporary {
                if owner.parent() == current {
                    temporary.push(directory.0.clone());
                }
            }
            let Ok((root, owner, _, _, _, _)) = scope.requests.get(current) else {
                break;
            };
            if owner.0 == root.0 {
                break;
            }
            current = owner.0;
        }
        let root = scope.requests.get(parent.parent()).unwrap().0.0;
        let witness = commands
            .spawn((Root(root), Owner(parent.parent()), CleanupWitness))
            .id();
        let route = cleanup.route(witness, root, wake.0.clone());
        let (task, flight, cleanup_flight) =
            Task::tracked(job.clone(), target, temporary, wake.0.clone(), route);
        commands
            .entity(witness)
            .insert((flight.clone(), cleanup_flight));
        commands.entity(entity).insert((
            Submitted,
            Root(scope.requests.get(parent.parent()).unwrap().0.0),
            flight,
            JobRequest(task),
        ));
        wake.0.wake_by_ref();
    }
}

type Releasing<'w, 's> = Query<
    'w,
    's,
    Entity,
    (
        With<Request>,
        Without<Released>,
        Or<(With<Complete>, With<Failed>)>,
    ),
>;

fn release(
    requests: Releasing,
    roots: Query<&Root>,
    results: Query<(Entity, &ChildOf), With<Io>>,
    flights: Query<(&Root, &Flight)>,
    dropped: Query<(), With<OutputsDropped>>,
    mut commands: Commands,
) {
    for entity in &requests {
        if dropped.contains(entity) {
            continue;
        };
        let Ok(owner) = roots.get(entity) else {
            continue;
        };
        if flights
            .iter()
            .any(|(root, flight)| root.0 == owner.0 && flight.pending())
        {
            continue;
        };
        commands.entity(entity).remove::<Lease>();
        for (result, parent) in &results {
            if parent.parent() == entity {
                commands
                    .entity(result)
                    .remove::<(TemporaryValue, ProcessValue, PendingValue, AcquiredLock)>();
            }
        }
        commands.entity(entity).insert(OutputsDropped);
    }
}

fn receive_cleanups(cleanup: Res<CleanupQueue>, mut commands: Commands) {
    while let Some((entity, data)) = cleanup.receive() {
        if let Ok(mut witness) = commands.get_entity(entity) {
            witness.insert(ReapRequest::new(data));
        } else {
            commands.spawn((
                Root(data.root()),
                data.io(),
                data.flight(),
                CleanupWitness,
                ReapRequest::new(data),
            ));
        }
    }
}

fn reap(
    runtime: Res<vmux_job::blocking::BlockingRuntime>,
    wake: Res<JobWake>,
    pending: Query<(Entity, &ReapRequest), Without<Reaping>>,
    mut commands: Commands,
) {
    for (entity, request) in &pending {
        if let Ok(task) = runtime.try_spawn(
            vmux_job::blocking::Lane::Process,
            Some(wake.0.clone()),
            request.job(),
        ) {
            commands.entity(entity).insert(Reaping(task));
        }
    }
}

fn collect_reaped(mut tasks: Query<(Entity, &mut Reaping)>, mut commands: Commands) {
    for (entity, mut task) in &mut tasks {
        if task.0.poll().is_some() {
            commands.entity(entity).remove::<(Reaping, ReapRequest)>();
        }
    }
}

fn released(
    requests: Releasing,
    dropped: Query<&Root, With<OutputsDropped>>,
    flights: Query<(&Root, &Flight)>,
    cleanups: Query<(&Root, &CleanupFlight)>,
    mut commands: Commands,
) {
    for entity in &requests {
        let Ok(owner) = dropped.get(entity) else {
            continue;
        };
        if flights
            .iter()
            .any(|(root, flight)| root.0 == owner.0 && flight.pending())
            || cleanups
                .iter()
                .any(|(root, flight)| root.0 == owner.0 && flight.pending())
        {
            continue;
        }
        commands.entity(entity).insert(Released);
    }
}

type Drained<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static Flight, &'static CleanupFlight),
    (With<CleanupWitness>, Without<ReapRequest>, Without<Reaping>),
>;

fn forget_cleanups(witnesses: Drained, mut commands: Commands) {
    for (entity, io, output) in &witnesses {
        if !io.pending() && !output.pending() {
            commands.entity(entity).despawn();
        }
    }
}

type Ownership<'w, 's> = Query<
    'w,
    's,
    (
        Option<&'static ChildOf>,
        Option<&'static Root>,
        Option<&'static crate::Attempt>,
    ),
>;

fn finish(
    requests: Finishing,
    ownership: Ownership,
    flights: Query<(&Root, &Flight)>,
    mut completions: MessageWriter<Completion>,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for (entity, captured, complete, failed) in &requests {
        if complete.is_none() && failed.is_none() {
            continue;
        }
        if flights
            .iter()
            .any(|(root, flight)| root.0 == captured.root && flight.pending())
        {
            continue;
        }
        let current = ownership.get(entity).is_ok_and(|(parent, root, attempt)| {
            parent.is_some_and(|parent| parent.parent() == captured.root)
                && root.is_some_and(|root| root.0 == captured.root)
                && attempt.is_some_and(|attempt| attempt.0 == captured.attempt)
        });
        let result = match failed {
            Some(failed) => Err(failed.0.clone()),
            None if current => Ok(()),
            None => Err(Failure::message("Development step ownership changed")),
        };
        completions.write(Completion {
            entity,
            context: captured.root,
            attempt: captured.attempt,
            result,
        });
        commands.entity(entity).insert(Sent);
        wake.0.wake_by_ref();
    }
}
