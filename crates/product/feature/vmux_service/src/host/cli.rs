use std::io;
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_api::protocol::{ClientMessage, ServiceMessage};
use vmux_ecs::cli::{CliArgValue, CliFlag, CliInvocation, CliOutcome};
use vmux_feature::manifest::FeaturePlugin;
use vmux_profile::ServicePaths;
use vmux_transport::service::ServiceCodec;

use crate::platform::{
    CliBeforeStop, CliInstallService, CliRemoteList, CliRemotePair, CliRemoteRevoke,
    CliStartService, CliUninstallService, ConnectedLocalStream, LocalReadTimeout,
    LocalWriteTimeout, SUPPORTS_SERVICE_CONTROL, ServiceLogsExecuted,
};
use crate::storage::handoff::RuntimeShutdown;
use crate::storage::service::ServiceFs;

mod attach;
mod daemon_client;
mod session;

pub struct ServiceCliPlugin;

impl Plugin for ServiceCliPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            FeaturePlugin::new(crate::Feature::MANIFEST),
            session::SessionCliPlugin,
        ))
        .add_systems(Update, route)
        .add_systems(
            Update,
            (
                status, start, stop, restart, logs, install, uninstall, pair, list, revoke,
            )
                .after(route),
        );
    }
}

#[derive(Component)]
struct PendingServiceStatus;

#[derive(Component)]
struct PendingServiceStart;

#[derive(Component)]
struct PendingServiceStop;

#[derive(Component)]
struct PendingServiceRestart;

#[derive(Component)]
struct PendingServiceLogs(bool);

#[derive(Component)]
struct PendingServiceInstall;

#[derive(Component)]
struct PendingServiceUninstall;

#[derive(Component)]
struct PendingRemotePair {
    reset: bool,
}

#[derive(Component)]
struct PendingRemoteList;

#[derive(Component)]
struct PendingRemoteRevoke(String);

fn route(
    invocations: Populated<(Entity, &CliInvocation), Added<CliInvocation>>,
    mut commands: Commands,
) {
    for (entity, invocation) in &invocations {
        let mut entity = commands.entity(entity);
        match invocation.command.as_str() {
            "service.status" => {
                entity.insert(PendingServiceStatus);
            }
            "service.start" => {
                entity.insert(PendingServiceStart);
            }
            "service.stop" => {
                entity.insert(PendingServiceStop);
            }
            "service.restart" => {
                entity.insert(PendingServiceRestart);
            }
            "service.logs" => {
                entity.insert(PendingServiceLogs(CliFlag::from((invocation, "follow")).0));
            }
            "service.install" => {
                entity.insert(PendingServiceInstall);
            }
            "service.uninstall" => {
                entity.insert(PendingServiceUninstall);
            }
            "remote.pair" => {
                entity.insert(PendingRemotePair {
                    reset: CliFlag::from((invocation, "reset")).0,
                });
            }
            "remote.list" => {
                entity.insert(PendingRemoteList);
            }
            "remote.revoke" => {
                if let Some(client_id) = CliArgValue::from((invocation, "client_id")).0 {
                    entity.insert(PendingRemoteRevoke(client_id.to_string()));
                } else {
                    entity.insert(CliOutcome::from(Result::<i32, io::Error>::Err(
                        io::Error::new(
                            io::ErrorKind::InvalidInput,
                            "client_id must be valid UTF-8",
                        ),
                    )));
                }
            }
            _ => {}
        }
    }
}

fn status(requests: Populated<Entity, Added<PendingServiceStatus>>, mut commands: Commands) {
    for entity in &requests {
        let (info, live) = StatusInfo::current();
        print!("{}", info.render());
        commands
            .entity(entity)
            .insert(CliOutcome::from(Ok(if live { 0 } else { 1 })));
    }
}

fn start(requests: Populated<Entity, Added<PendingServiceStart>>, mut commands: Commands) {
    for entity in &requests {
        let result = CliStartService::try_from((
            ServiceStartWait::is_live as fn() -> bool,
            ServiceStartWait::wait_for_default as fn() -> io::Result<()>,
        ))
        .map(|code| code.0);
        commands.entity(entity).insert(CliOutcome::from(result));
    }
}

fn stop(requests: Populated<Entity, Added<PendingServiceStop>>, mut commands: Commands) {
    for entity in &requests {
        let result = ServiceStop::current().map(|_| 0);
        commands.entity(entity).insert(CliOutcome::from(result));
    }
}

#[derive(Clone, Copy)]
struct ServiceStartWait(Duration);

impl ServiceStartWait {
    fn is_live() -> bool {
        StatusInfo::live().is_some()
    }

    fn wait_for_default() -> io::Result<()> {
        Self(Duration::from_secs(5)).wait()
    }

    fn wait(self) -> io::Result<()> {
        let deadline = Instant::now() + self.0;
        loop {
            if Self::is_live() {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "Vmux service did not start for the selected data root and profile",
                ));
            }
            thread::sleep(Duration::from_millis(25));
        }
    }
}

#[derive(Clone, Copy)]
struct ServiceStop(Duration);

impl ServiceStop {
    fn current() -> io::Result<()> {
        Self(Duration::from_secs(5)).stop()
    }

    fn stop(self) -> io::Result<()> {
        let paths = ServicePaths::current();
        let _desktop = vmux_profile::DataLease::reserve_desktop()?;
        let _ = CliBeforeStop::try_from(())?;
        RuntimeShutdown::try_from((
            paths.socket().as_path(),
            paths.daemon_lock().as_path(),
            self.0,
        ))
        .map(|_| ())
    }
}

fn restart(requests: Populated<Entity, Added<PendingServiceRestart>>, mut commands: Commands) {
    for entity in &requests {
        let stop = if SUPPORTS_SERVICE_CONTROL {
            ServiceStop::current()
        } else {
            Ok(())
        };
        let result = stop.and_then(|()| {
            CliStartService::try_from((
                ServiceStartWait::is_live as fn() -> bool,
                ServiceStartWait::wait_for_default as fn() -> io::Result<()>,
            ))
            .map(|code| code.0)
        });
        commands.entity(entity).insert(CliOutcome::from(result));
    }
}

fn logs(
    requests: Populated<(Entity, &PendingServiceLogs), Added<PendingServiceLogs>>,
    mut commands: Commands,
) {
    for (entity, request) in &requests {
        let result = ServiceLogsExecuted::try_from((
            ServicePaths::current().current_log().as_path(),
            request.0,
        ))
        .map(|code| code.0);
        commands.entity(entity).insert(CliOutcome::from(result));
    }
}

fn install(requests: Populated<Entity, Added<PendingServiceInstall>>, mut commands: Commands) {
    for entity in &requests {
        let result = CliInstallService::try_from(()).map(|code| code.0);
        commands.entity(entity).insert(CliOutcome::from(result));
    }
}

fn uninstall(requests: Populated<Entity, Added<PendingServiceUninstall>>, mut commands: Commands) {
    for entity in &requests {
        let result = CliUninstallService::try_from(()).map(|code| code.0);
        commands.entity(entity).insert(CliOutcome::from(result));
    }
}

fn pair(
    requests: Populated<(Entity, &PendingRemotePair), Added<PendingRemotePair>>,
    mut commands: Commands,
) {
    for (entity, request) in &requests {
        let result = CliRemotePair::try_from(request.reset).map(|code| code.0);
        commands.entity(entity).insert(CliOutcome::from(result));
    }
}

fn list(requests: Populated<Entity, Added<PendingRemoteList>>, mut commands: Commands) {
    for entity in &requests {
        let result = CliRemoteList::try_from(()).map(|code| code.0);
        commands.entity(entity).insert(CliOutcome::from(result));
    }
}

fn revoke(
    requests: Populated<(Entity, &PendingRemoteRevoke), Added<PendingRemoteRevoke>>,
    mut commands: Commands,
) {
    for (entity, request) in &requests {
        let result = CliRemoteRevoke::try_from(request.0.as_str()).map(|code| code.0);
        commands.entity(entity).insert(CliOutcome::from(result));
    }
}

#[derive(Debug, Clone)]
struct StatusInfo {
    pub profile: String,
    pub pid: Option<i32>,
    pub uptime: Option<Duration>,
    pub socket: PathBuf,
    pub identity_short: Option<String>,
    pub process_count: Option<u32>,
}

impl StatusInfo {
    fn current() -> (Self, bool) {
        let live = Self::live();
        let info = Self {
            profile: ServicePaths::build_profile().to_string(),
            pid: Self::pid(),
            uptime: live.map(|(seconds, _)| Duration::from_secs(seconds)),
            socket: ServicePaths::current().socket(),
            identity_short: Self::identity_short(),
            process_count: live.map(|(_, count)| count),
        };
        (info, live.is_some())
    }

    fn render(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!("profile     {}\n", self.profile));
        out.push_str(&format!(
            "pid         {}\n",
            self.pid
                .map(|p| p.to_string())
                .unwrap_or_else(|| "-".into())
        ));
        out.push_str(&format!(
            "uptime      {}\n",
            self.uptime
                .map(Self::format_uptime)
                .unwrap_or_else(|| "-".into())
        ));
        out.push_str(&format!("socket      {}\n", self.socket.display()));
        out.push_str(&format!(
            "identity    {}\n",
            self.identity_short.clone().unwrap_or_else(|| "-".into())
        ));
        out.push_str(&format!(
            "processes   {}\n",
            self.process_count
                .map(|c| c.to_string())
                .unwrap_or_else(|| "-".into())
        ));
        out
    }

    fn format_uptime(duration: Duration) -> String {
        let seconds = duration.as_secs();
        let (hours, remaining) = (seconds / 3600, seconds % 3600);
        let (minutes, seconds) = (remaining / 60, remaining % 60);
        if hours > 0 {
            format!("{hours}h {minutes}m {seconds}s")
        } else if minutes > 0 {
            format!("{minutes}m {seconds}s")
        } else {
            format!("{seconds}s")
        }
    }

    fn pid() -> Option<i32> {
        ServiceFs(&ServicePaths::current().pid())
            .read_to_string()
            .ok()
            .and_then(|value| value.trim().parse().ok())
    }

    fn identity_short() -> Option<String> {
        ServiceFs(&ServicePaths::current().identity())
            .read_to_string()
            .ok()
            .map(|value| {
                let mut hash: u64 = 5381;
                for byte in value.trim().bytes() {
                    hash = hash.wrapping_mul(33).wrapping_add(byte as u64);
                }
                let folded = (hash as u32) ^ ((hash >> 32) as u32);
                format!("{folded:08x}")
            })
    }

    fn live() -> Option<(u64, u32)> {
        let result = (|| {
            let mut stream =
                ConnectedLocalStream::try_from(ServicePaths::current().socket().as_path())?.0;
            let _ = LocalReadTimeout::try_from((&stream, Some(Duration::from_secs(2))))?;
            let _ = LocalWriteTimeout::try_from((&stream, Some(Duration::from_secs(2))))?;
            ServiceCodec::default().write_client_blocking(&mut stream, &ClientMessage::Status)?;
            let mut reader = io::BufReader::new(&mut stream);
            ServiceCodec::default().read_service_blocking(&mut reader)
        })();
        match result {
            Ok(Some(ServiceMessage::StatusResponse {
                uptime_secs,
                process_count,
            })) => Some((uptime_secs, process_count)),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use std::collections::BTreeMap;
    #[cfg(unix)]
    use std::os::unix::ffi::OsStringExt;

    use super::*;

    #[test]
    fn format_uptime_formats_segments() {
        assert_eq!(StatusInfo::format_uptime(Duration::from_secs(0)), "0s");
        assert_eq!(StatusInfo::format_uptime(Duration::from_secs(45)), "45s");
        assert_eq!(StatusInfo::format_uptime(Duration::from_secs(75)), "1m 15s");
        assert_eq!(
            StatusInfo::format_uptime(Duration::from_secs(3601)),
            "1h 0m 1s"
        );
    }

    #[test]
    fn render_shows_every_field() {
        let info = StatusInfo {
            profile: "dev".into(),
            pid: Some(12345),
            uptime: Some(Duration::from_secs(60)),
            socket: PathBuf::from("/tmp/vmux-dev.sock"),
            identity_short: Some("abcd1234".into()),
            process_count: Some(2),
        };
        let out = info.render();
        assert!(out.contains("profile     dev"));
        assert!(out.contains("pid         12345"));
        assert!(out.contains("uptime      1m 0s"));
        assert!(out.contains("socket      /tmp/vmux-dev.sock"));
        assert!(out.contains("identity    abcd1234"));
        assert!(out.contains("processes   2"));
    }

    #[test]
    fn render_shows_dashes_when_unknown() {
        let info = StatusInfo {
            profile: "dev".into(),
            pid: None,
            uptime: None,
            socket: PathBuf::from("/tmp/vmux-dev.sock"),
            identity_short: None,
            process_count: None,
        };
        let out = info.render();
        assert!(out.contains("pid         -"));
        assert!(out.contains("uptime      -"));
        assert!(out.contains("identity    -"));
        assert!(out.contains("processes   -"));
    }

    #[cfg(unix)]
    #[test]
    fn remote_revoke_rejects_non_utf8_client_id_without_hanging() {
        let mut app = App::new();
        app.add_plugins(ServiceCliPlugin);
        let mut arguments = BTreeMap::new();
        arguments.insert(
            "client_id".to_string(),
            vec![OsStringExt::from_vec(vec![0xff])],
        );
        let entity = app
            .world_mut()
            .spawn(CliInvocation {
                command: "remote.revoke".into(),
                arguments,
            })
            .id();

        app.update();

        let result = app
            .world()
            .get::<CliOutcome>(entity)
            .expect("non-UTF-8 client_id should produce a CliOutcome error");
        assert!(result.0.is_err());
    }
}
