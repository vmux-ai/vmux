use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::Duration;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};
use vmux_ecs::cli::{CliInvocation, CliResult};
use vmux_ecs::{CreatedAt, Operation, OperationState};

use crate::Result;
use crate::environment::Environment;
use crate::execution::Failure;
use crate::signals::Signals;
use installer::{Guard, Published, Verified};

mod installer;
mod transitions;
mod workers;

pub struct UpdatesPlugin;

impl bevy_app::Plugin for UpdatesPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<StepFailed>()
            .add_message::<Inspected>()
            .add_message::<Saved>()
            .add_message::<CheckedManifest>()
            .add_message::<Downloaded>()
            .add_message::<PublishedArtifact>()
            .add_message::<HandedOffProcess>()
            .add_plugins((workers::WorkersPlugin, transitions::TransitionsPlugin))
            .configure_sets(
                Update,
                (
                    Step::Accept,
                    Step::Receive,
                    Step::Apply,
                    Step::Select,
                    Step::Start,
                )
                    .chain(),
            )
            .add_systems(Update, accept.in_set(Step::Accept));
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Step {
    Accept,
    Receive,
    Apply,
    Select,
    Start,
}

impl UpdatesPlugin {
    pub fn automatic() -> Option<u8> {
        AutoUpdateSession(std::env::args_os().skip(1).collect()).run()
    }
}

struct AutoUpdateSession(Vec<std::ffi::OsString>);

impl AutoUpdateSession {
    fn run(self) -> Option<u8> {
        for argument in &self.0 {
            if argument == "--" {
                break;
            }
            if matches!(
                argument.to_str(),
                Some("-h" | "--help" | "-V" | "--version")
            ) {
                return None;
            }
        }
        if std::env::var_os("VMUX_CLI_UPDATE_HANDOFF").is_some()
            || self.0.first().is_some_and(|n| n == "update")
        {
            return None;
        }
        let mut app = App::new();
        app.add_plugins(UpdatesPlugin);
        let operation = app.world_mut().spawn(Request::automatic()).id();
        loop {
            app.update();
            if let Some(result) = app.world().get::<CliResult>(operation) {
                if let Some(handoff) = app.world().get::<HandedOff>(operation) {
                    return Some(handoff.0);
                }
                if let Err(error) = &result.0 {
                    eprintln!("CLI update unavailable: {error}");
                }
                return crate::platform::SignalPending::from(())
                    .0
                    .map(|signal| (128 + signal) as u8);
            }
            thread::park_timeout(Duration::from_millis(100));
        }
    }
}

#[derive(Component, Clone)]
pub(super) struct Request {
    pub(super) automatic: bool,
    pub(super) check: bool,
    pub(super) channel: Option<Channel>,
    pub(super) enabled: Option<bool>,
}

impl Request {
    fn automatic() -> Self {
        Self {
            automatic: true,
            check: false,
            channel: None,
            enabled: None,
        }
    }

    fn invocation(invocation: &CliInvocation) -> Self {
        Self {
            automatic: false,
            check: vmux_ecs::cli::CliFlag::from((invocation, "check")).0,
            channel: vmux_ecs::cli::CliArgValue::from((invocation, "channel"))
                .0
                .map(|value| match value {
                    "preview" => Channel::Preview,
                    _ => Channel::Stable,
                }),
            enabled: vmux_ecs::cli::CliArgValue::from((invocation, "auto"))
                .0
                .map(|value| value == "on"),
        }
    }
}

#[derive(Component, Clone, Deserialize, Serialize)]
pub(crate) struct Preferences {
    pub(crate) channel: Channel,
    pub(crate) enabled: bool,
    pub(crate) last_check: Option<u64>,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            channel: Channel::Stable,
            enabled: true,
            last_check: None,
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Channel {
    #[default]
    Stable,
    Preview,
}

impl Channel {
    pub(crate) fn endpoint(self) -> &'static str {
        match self {
            Self::Stable => "https://vmux.ai/updates.json",
            Self::Preview => {
                "https://github.com/vmux-ai/vmux/releases/download/nightly/updates-preview.json"
            }
        }
    }
}

#[derive(Component, Clone)]
pub(crate) struct Release {
    pub(crate) version: String,
}

#[derive(Deserialize)]
pub(crate) struct Manifest {
    pub(crate) version: String,
    #[serde(default)]
    pub(crate) cli: BTreeMap<String, Download>,
}

#[derive(Component, Clone, Deserialize)]
pub(crate) struct Download {
    pub(crate) url: String,
    pub(crate) signature: String,
}

#[derive(Component)]
struct Accepted;

#[derive(Component)]
pub(super) struct CheckAfterSave;

#[derive(Component)]
pub(super) struct Checked;

#[derive(Component, Clone)]
pub(crate) struct Installation {
    pub(crate) executable: PathBuf,
    pub(crate) root: PathBuf,
    pub(crate) version: String,
    pub(crate) platform: String,
    pub(crate) key: String,
    pub(crate) release_compatible: bool,
    pub(crate) environment: Environment,
}

#[derive(Clone, Copy)]
pub(crate) struct InstallationPolicy {
    pub(crate) standalone: bool,
    pub(crate) trusted: bool,
}

impl From<&Installation> for InstallationPolicy {
    fn from(installation: &Installation) -> Self {
        let mut standalone = installation.release_compatible
            && !installation.executable.parent().is_some_and(|parent| {
                parent.join(".cargo-lock").exists() || parent.join(".fingerprint").is_dir()
            })
            && installation
                .executable
                .file_name()
                .is_some_and(|name| name == "vmux");
        if standalone {
            for component in installation.executable.components() {
                let name = component.as_os_str();
                if name == "target"
                    || name == ".vmux"
                    || name == ".build-tools"
                    || Path::new(name)
                        .extension()
                        .is_some_and(|extension| extension == "app")
                {
                    standalone = false;
                    break;
                }
            }
        }
        Self {
            standalone,
            trusted: !installation.key.trim().is_empty(),
        }
    }
}

#[derive(Component)]
pub(super) struct Lease(pub(super) Arc<Guard>);

#[derive(Component)]
pub(super) struct Attempt(pub(super) u64);

#[derive(Component)]
pub(super) struct HandedOff(pub(super) u8);

#[derive(Component)]
pub(super) struct ActiveStep;

#[derive(Bundle)]
pub(super) struct ActiveStepBundle<S: Component> {
    parent: ChildOf,
    name: Name,
    created: CreatedAt,
    state: OperationState,
    attempt: Attempt,
    marker: ActiveStep,
    step: S,
}

impl<S: Component> From<(Entity, S)> for ActiveStepBundle<S> {
    fn from((parent, step): (Entity, S)) -> Self {
        Self {
            parent: ChildOf(parent),
            name: Name::new("CLI update step"),
            created: CreatedAt::now(),
            state: OperationState::Running,
            attempt: Attempt(0),
            marker: ActiveStep,
            step,
        }
    }
}

#[derive(Component)]
pub(super) struct ActiveRunning;

#[derive(Component, Clone)]
pub(super) struct InspectStep(pub(super) bool);

#[derive(Component, Clone)]
pub(super) struct SaveStep(pub(super) Preferences);

#[derive(Component, Clone)]
pub(super) struct CheckStep(pub(super) Channel);

#[derive(Component, Clone)]
pub(super) struct DownloadStep {
    pub(super) version: String,
    pub(super) download: Download,
}

#[derive(Component, Clone)]
pub(super) struct PublishStep(pub(super) Verified);

#[derive(Component, Clone)]
pub(super) struct HandoffStep(pub(super) Published);

#[derive(Component)]
pub(super) struct Running<T: Send + 'static> {
    pub(super) attempt: u64,
    receiver: Mutex<mpsc::Receiver<std::result::Result<T, Failure>>>,
}

impl<T: Send + 'static> Running<T> {
    pub(super) fn spawn(
        attempt: u64,
        lease: Option<Arc<Guard>>,
        work: impl FnOnce() -> Result<T> + Send + 'static,
    ) -> (Self, ActiveRunning) {
        let wake = thread::current();
        let (sender, receiver) = mpsc::sync_channel(1);
        thread::spawn(move || {
            let _lease = lease;
            let result = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)) {
                Ok(result) => result.map_err(Failure::from_error),
                Err(_) => Err(Failure::message("CLI update worker panicked")),
            };
            let _ = sender.send(result);
            wake.unpark();
        });
        (
            Self {
                attempt,
                receiver: Mutex::new(receiver),
            },
            ActiveRunning,
        )
    }
}

pub(super) struct RunningOutcome<T>(pub(super) Option<std::result::Result<T, Failure>>);

impl<T: Send + 'static> From<&Running<T>> for RunningOutcome<T> {
    fn from(running: &Running<T>) -> Self {
        let receiver = running.receiver.lock().unwrap();
        let outcome = match receiver.try_recv() {
            Ok(result) => Some(result),
            Err(mpsc::TryRecvError::Disconnected) => {
                Some(Err(Failure::message("CLI update worker disconnected")))
            }
            Err(mpsc::TryRecvError::Empty) => None,
        };
        Self(outcome)
    }
}

#[derive(Message)]
pub(super) struct StepFailed {
    pub(super) entity: Entity,
    pub(super) attempt: u64,
    pub(super) error: Failure,
}

#[derive(Message)]
pub(super) struct Inspected {
    pub(super) entity: Entity,
    pub(super) attempt: u64,
    pub(super) outcome: Option<(Preferences, Arc<Guard>)>,
}

#[derive(Message)]
pub(super) struct Saved {
    pub(super) entity: Entity,
    pub(super) attempt: u64,
}

#[derive(Message)]
pub(super) struct CheckedManifest {
    pub(super) entity: Entity,
    pub(super) attempt: u64,
    pub(super) manifest: Manifest,
}

#[derive(Message)]
pub(super) struct Downloaded {
    pub(super) entity: Entity,
    pub(super) attempt: u64,
    pub(super) verified: Verified,
}

#[derive(Message)]
pub(super) struct PublishedArtifact {
    pub(super) entity: Entity,
    pub(super) attempt: u64,
    pub(super) published: Published,
}

#[derive(Message)]
pub(super) struct HandedOffProcess {
    pub(super) entity: Entity,
    pub(super) attempt: u64,
    pub(super) code: u8,
}

type Incoming<'w, 's> =
    Query<'w, 's, (Entity, &'static CliInvocation), (Without<Request>, Without<CliResult>)>;
type Requests<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static Request, Option<&'static Installation>),
    (Without<Accepted>, Without<CliResult>),
>;
pub(super) type Selection<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Request,
        &'static Installation,
        &'static Preferences,
        Option<&'static Children>,
        Option<&'static Checked>,
        Option<&'static Release>,
    ),
    Without<CliResult>,
>;
pub(super) type ActiveSteps<'w, 's> =
    Query<'w, 's, (&'static ChildOf, &'static Attempt), With<ActiveRunning>>;
pub(super) type ActiveInstallations<'w, 's> =
    Query<'w, 's, (&'static Installation, Option<&'static Lease>), Without<CliResult>>;
pub(super) type InspectRunning<'w, 's> =
    Query<'w, 's, (Entity, &'static Running<Option<(Preferences, Arc<Guard>)>>)>;
pub(super) type ReleaseSelection<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Request,
        &'static Installation,
        &'static Release,
        Option<&'static Children>,
    ),
    Without<CliResult>,
>;

fn accept(
    invocations: Incoming,
    requests: Requests,
    signals: Option<Res<Signals>>,
    mut commands: Commands,
) {
    for (entity, invocation) in &invocations {
        if invocation.command == "dx.update" {
            commands
                .entity(entity)
                .insert(Request::invocation(invocation));
            thread::current().unpark();
        }
    }
    for (entity, request, supplied) in &requests {
        let installation = match supplied {
            Some(installation) => installation.clone(),
            None => {
                let environment = Environment::current();
                let root = match environment.get("VMUX_CLI_UPDATE_ROOT") {
                    Some(path) => Ok(PathBuf::from(path)),
                    None => environment
                        .required("HOME")
                        .map(|home| PathBuf::from(home).join(".vmux/cli")),
                };
                let key = if cfg!(any(test, debug_assertions)) {
                    match environment.get("VMUX_UPDATE_PUBLIC_KEY") {
                        Some(key) => key.to_string_lossy().into_owned(),
                        None => option_env!("VMUX_UPDATE_PUBLIC_KEY")
                            .unwrap_or_default()
                            .to_string(),
                    }
                } else {
                    option_env!("VMUX_UPDATE_PUBLIC_KEY")
                        .unwrap_or_default()
                        .to_string()
                };
                let platform = match (std::env::consts::OS, std::env::consts::ARCH) {
                    ("macos", "aarch64") => "macos-aarch64",
                    ("macos", "x86_64") => "macos-x86_64",
                    ("linux", "x86_64") => "linux-x86_64",
                    ("linux", "aarch64") => "linux-aarch64",
                    _ => "unsupported",
                };
                let resolved = root.and_then(|root| {
                    Ok(Installation {
                        executable: std::env::current_exe()?.canonicalize()?,
                        root,
                        version: env!("CARGO_PKG_VERSION").into(),
                        platform: platform.into(),
                        key,
                        release_compatible: !cfg!(feature = "runtime-cli"),
                        environment,
                    })
                });
                match resolved {
                    Ok(installation) => {
                        commands.entity(entity).insert(installation);
                        thread::current().unpark();
                    }
                    Err(error) => {
                        commands
                            .entity(entity)
                            .insert(CliResult(Err(error.to_string())));
                    }
                }
                continue;
            }
        };
        let policy = InstallationPolicy::from(&installation);
        if request.automatic && (!policy.standalone || !policy.trusted) {
            commands.entity(entity).insert(CliResult::default());
            continue;
        }
        if signals.is_none() {
            match Signals::install() {
                Ok(signals) => {
                    commands.insert_resource(signals);
                }
                Err(error) => {
                    commands
                        .entity(entity)
                        .insert(CliResult(Err(error.to_string())));
                    continue;
                }
            }
        }
        commands.entity(entity).insert((
            Accepted,
            Operation::bundle("dx.update").unwrap().running(),
            Name::new("CLI release update"),
            CreatedAt::now(),
            installation,
        ));
        commands.spawn(ActiveStepBundle::from((
            entity,
            InspectStep(request.automatic),
        )));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{Engine, engine::general_purpose::STANDARD};
    use std::os::unix::fs::PermissionsExt;
    use std::time::Instant;

    struct Fixture {
        directory: tempfile::TempDir,
        installation: Installation,
    }

    impl Fixture {
        fn new() -> Self {
            let directory = tempfile::tempdir().unwrap();
            let executable = directory.path().join("bin/vmux");
            std::fs::create_dir_all(executable.parent().unwrap()).unwrap();
            std::fs::write(&executable, "#!/bin/sh\nprintf 'old CLI\\n'\n").unwrap();
            std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o755)).unwrap();
            let archive = directory.path().join("cli.tar.gz");
            std::fs::write(&archive, STANDARD.decode("H4sIAAAAAAAA/+3Suw5AQBCFYbWnWFHomIIV76KhEAobcYvHt7YS0boU/9ecyTRniln7ZfMeJlaeZS6ta4qkp9nttdapp+Tpww7LNFejrXyj64fCIKk7k0ytP4ydmRsVrfYjVBFLLKWJ/K/vAwAAAAAAAAAAAAAAAADc2wGosz4BACgAAA==").unwrap()).unwrap();
            let manifest = directory.path().join("manifest.json");
            std::fs::write(&manifest, serde_json::to_vec(&serde_json::json!({
                "version": "v9.0.0",
                "cli": { "macos-aarch64": { "url": "https://fixture/cli.tar.gz", "signature": "dW50cnVzdGVkIGNvbW1lbnQ6IGZpeHR1cmUgc2lnbmF0dXJlClJVUURBd01EQXdNREE4cmpXd2x2VzZZM0ZPcytqVUtCR2x1M3lRT1liYytsTUZHWkdOTitBdStreFBrK0pmNVpiNko2Y2IvemVMT1EzbThnbTZ1Um1OaWYxdHJrS2FydmR3VT0KdHJ1c3RlZCBjb21tZW50OiB0aW1lc3RhbXA6MQlmaWxlOmNsaS50YXIuZ3oKanhaN3hvbG0vOXBLbjFvbkoxZG9ZdFZpUXRaeHBHd3l4Nmdaa043VU9NWEtoTHhuVDdXY3E5NFNXVmRZK2wwbHNya0lZSVA5Tjd3aUlpN0hTSlk3Q1E9PQo=" } }
            })).unwrap()).unwrap();
            let curl = directory.path().join("curl");
            std::fs::write(
                &curl,
                r#"#!/bin/sh
printf '%s\n' "$*" >> "$TEST_CURL_LOG"
case "$*" in
    *--output*)
        while [ "$#" -gt 0 ]; do
            if [ "$1" = --output ]; then cp "$TEST_ARCHIVE" "$2"; exit $?; fi
            shift
        done
        exit 1 ;;
    *) cat "$TEST_MANIFEST" ;;
esac
"#,
            )
            .unwrap();
            std::fs::set_permissions(&curl, std::fs::Permissions::from_mode(0o755)).unwrap();
            let mut environment = crate::environment::Environment::current();
            environment.set("CURL_BIN", curl.as_os_str());
            environment.set("TEST_ARCHIVE", archive.as_os_str());
            environment.set("TEST_MANIFEST", manifest.as_os_str());
            environment.set(
                "TEST_CURL_LOG",
                directory.path().join("curl.log").as_os_str(),
            );
            let installation = Installation {
                executable,
                root: directory.path().join("updates"),
                version: "8.0.0".into(),
                platform: "macos-aarch64".into(),
                release_compatible: true,
                key: "dW50cnVzdGVkIGNvbW1lbnQ6IGZpeHR1cmUgcHVibGljIGtleQpSV1FEQXdNREF3TURBK3BLYkdQaW5GSUt2dlZRZXhNdXhmbVZSM2F1dnI1N2trSWU2bWtVUnRJcwo=".into(),
                environment,
            };
            Self {
                directory,
                installation,
            }
        }

        fn run(&self, request: Request) -> bool {
            let mut app = App::new();
            app.add_plugins(UpdatesPlugin);
            let operation = app
                .world_mut()
                .spawn((request, self.installation.clone()))
                .id();
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                app.update();
                if let Some(result) = app.world().get::<CliResult>(operation) {
                    assert!(matches!(
                        app.world().get::<OperationState>(operation),
                        Some(
                            OperationState::Succeeded
                                | OperationState::Failed
                                | OperationState::Canceled
                        )
                    ));
                    return result.0 == Ok(0);
                }
                assert!(Instant::now() < deadline, "CLI update operation stalled");
                thread::park_timeout(Duration::from_millis(10));
            }
        }

        fn manual(&self, channel: Channel) -> Request {
            Request {
                automatic: false,
                check: false,
                channel: Some(channel),
                enabled: None,
            }
        }

        fn requests(&self) -> String {
            std::fs::read_to_string(self.directory.path().join("curl.log")).unwrap()
        }
    }

    #[test]
    fn automatic_update_skips_a_busy_installation_without_network_or_binary_mutation() {
        let fixture = Fixture::new();
        let _lease =
            installer::AcquiredUpdateLock::try_from((fixture.installation.root.clone(), false))
                .unwrap()
                .0
                .unwrap();
        let original = std::fs::read(&fixture.installation.executable).unwrap();
        assert!(fixture.run(Request::automatic()));
        assert_eq!(
            std::fs::read(&fixture.installation.executable).unwrap(),
            original
        );
        assert!(!fixture.directory.path().join("curl.log").exists());
    }

    #[test]
    fn download_file_limit_stops_an_overflowing_tool_before_its_completion_side_effect() {
        let mut fixture = Fixture::new();
        let curl = fixture.directory.path().join("curl");
        let overflow = fixture.directory.path().join("overflow");
        fixture
            .installation
            .environment
            .set("TEST_OVERFLOW", overflow.as_os_str());
        std::fs::write(
            curl,
            r#"#!/bin/sh
case "$*" in
    *--output*)
        while [ "$#" -gt 0 ]; do
            if [ "$1" = --output ]; then
                dd if=/dev/zero of="$2" bs=1048576 count=65 2>/dev/null || exit $?
                touch "$TEST_OVERFLOW"
                exit 0
            fi
            shift
        done
        exit 1 ;;
    *) cat "$TEST_MANIFEST" ;;
esac
"#,
        )
        .unwrap();
        let original = std::fs::read(&fixture.installation.executable).unwrap();
        assert!(!fixture.run(fixture.manual(Channel::Preview)));
        assert!(!overflow.exists());
        assert_eq!(
            std::fs::read(&fixture.installation.executable).unwrap(),
            original
        );
    }

    #[test]
    fn production_update_lifecycle_verifies_publishes_and_preserves_channel_preferences() {
        if std::env::var_os("VMUX_UPDATE_TEST_ISOLATED").is_none() {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .arg("--exact")
                .arg("updates::tests::production_update_lifecycle_verifies_publishes_and_preserves_channel_preferences")
                .arg("--test-threads=1")
                .env("VMUX_UPDATE_TEST_ISOLATED", "1")
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            return;
        }
        let mut managed = Fixture::new();
        managed.installation.release_compatible = false;
        let original = std::fs::read(&managed.installation.executable).unwrap();
        assert!(!managed.run(managed.manual(Channel::Preview)));
        assert_eq!(
            std::fs::read(&managed.installation.executable).unwrap(),
            original
        );
        assert!(!managed.requests().contains("--output"));
        let mut fixture = Fixture::new();
        let signed_archive = std::fs::read(fixture.directory.path().join("cli.tar.gz")).unwrap();
        assert!(fixture.run(fixture.manual(Channel::Preview)));
        let binary = std::fs::read(&fixture.installation.executable).unwrap();
        let output = std::process::Command::new(&fixture.installation.executable)
            .arg("--version")
            .output()
            .unwrap();
        assert!(output.status.success());
        assert_eq!(output.stdout, b"vmux 9.0.0\n");
        fixture.installation.version = "9.0.0".into();
        let requests = fixture.requests();
        assert!(requests.contains("/nightly/updates-preview.json"));
        assert!(fixture.run(Request::automatic()));
        assert_eq!(fixture.requests(), requests);
        let preferences = installer::LoadedPreferences::try_from(fixture.installation.root.clone())
            .unwrap()
            .0;
        assert!(preferences.channel == Channel::Preview);
        assert!(preferences.last_check.is_some());

        fixture.installation.version = "8.0.0".into();
        std::fs::write(
            fixture.directory.path().join("cli.tar.gz"),
            b"corrupt archive",
        )
        .unwrap();
        assert!(!fixture.run(fixture.manual(Channel::Stable)));
        assert_eq!(
            std::fs::read(&fixture.installation.executable).unwrap(),
            binary
        );
        assert!(
            installer::LoadedPreferences::try_from(fixture.installation.root.clone())
                .unwrap()
                .0
                .channel
                == Channel::Stable
        );
        assert!(fixture.requests().contains("https://vmux.ai/updates.json"));
        fixture.installation.version = "10.0.0".into();
        std::fs::write(
            &fixture.installation.executable,
            "#!/bin/sh\nprintf 'vmux 10.0.0\\n'\n",
        )
        .unwrap();
        std::fs::write(fixture.directory.path().join("cli.tar.gz"), signed_archive).unwrap();
        assert!(fixture.run(fixture.manual(Channel::Stable)));
        let output = std::process::Command::new(&fixture.installation.executable)
            .arg("--version")
            .output()
            .unwrap();
        assert_eq!(output.stdout, b"vmux 9.0.0\n");
        let mut disabled =
            installer::LoadedPreferences::try_from(fixture.installation.root.clone())
                .unwrap()
                .0;
        disabled.enabled = false;
        disabled.last_check = None;
        installer::SavedPreferences::try_from((fixture.installation.root.clone(), disabled))
            .unwrap();
        let requests = fixture.requests();
        assert!(fixture.run(Request::automatic()));
        assert_eq!(fixture.requests(), requests);
    }
}
