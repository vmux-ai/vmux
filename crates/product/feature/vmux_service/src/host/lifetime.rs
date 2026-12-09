use bevy_ecs::prelude::Resource;

#[derive(Resource)]
pub(super) struct Lifetime {
    pub(super) socket: std::path::PathBuf,
    pub(super) lock: std::path::PathBuf,
    pub(super) child: Option<std::process::Child>,
    pub(super) launched: bool,
    #[cfg(target_os = "macos")]
    pub(super) managed: Option<crate::LaunchAgent>,
}

impl Default for Lifetime {
    fn default() -> Self {
        let paths = crate::ServicePaths::current();
        Self {
            socket: paths.socket(),
            lock: paths.daemon_lock(),
            child: None,
            launched: false,
            #[cfg(target_os = "macos")]
            managed: if crate::ServicePaths::build_profile() == "release"
                && !vmux_profile::SessionEnvironment::requires_inherited_service_environment()
            {
                Some(crate::LaunchAgent::for_profile("release"))
            } else {
                None
            },
        }
    }
}

pub(super) struct LifetimeShutdown<'a>(pub(super) &'a mut Lifetime);

impl LifetimeShutdown<'_> {
    pub(super) fn stop(&mut self) -> std::io::Result<()> {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while self.0.launched && (!self.0.socket.exists() || !self.0.lock.exists()) {
            if let Some(child) = &mut self.0.child
                && matches!(child.try_wait(), Ok(Some(_)))
            {
                self.0.child = None;
                return Ok(());
            }
            if std::time::Instant::now() >= deadline {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        let ready = self.0.socket.exists() && self.0.lock.exists();
        let result = if self.0.launched && !ready {
            Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "Vmux service did not finish startup before shutdown",
            ))
        } else {
            crate::RuntimeHandoff::shutdown_runtime(
                &self.0.socket,
                &self.0.lock,
                deadline.saturating_duration_since(std::time::Instant::now()),
            )
        };
        #[cfg(target_os = "macos")]
        let result = if self.0.child.is_none()
            && let Some(agent) = &self.0.managed
            && let Err(error) = &result
            && matches!(
                error.kind(),
                std::io::ErrorKind::TimedOut
                    | std::io::ErrorKind::WouldBlock
                    | std::io::ErrorKind::ConnectionReset
                    | std::io::ErrorKind::BrokenPipe
            ) {
            agent.bootout()?;
            crate::RuntimeHandoff::shutdown_runtime(
                &self.0.socket,
                &self.0.lock,
                std::time::Duration::from_secs(3),
            )
        } else {
            result
        };
        if let Some(mut child) = self.0.child.take() {
            while matches!(child.try_wait(), Ok(None)) && std::time::Instant::now() < deadline {
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            if !matches!(child.try_wait(), Ok(Some(_))) {
                let _ = child.kill();
            }
            if let Err(error) = child.wait()
                && result.is_ok()
            {
                return Err(error);
            }
        }
        result
    }
}

impl Drop for Lifetime {
    fn drop(&mut self) {
        if let Some(child) = self.child.take() {
            let _ = vmux_spawn::Reaper::start(child);
        }
    }
}
