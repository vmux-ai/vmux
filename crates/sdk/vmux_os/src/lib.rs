use bevy_app::{App, Plugin};
#[cfg(feature = "installer-jobs")]
use installer::{
    activation::PackageActivationPlugin, http::ArtifactHttpPlugin, install_io::InstallIoPlugin,
    temporary::TemporaryIoPlugin,
};

#[cfg(feature = "acl")]
pub mod acl;
#[cfg(feature = "autostart")]
pub mod autostart;
#[cfg(feature = "crash")]
pub mod crash;
#[cfg(feature = "installer")]
pub mod installer;
#[cfg(feature = "notify")]
pub mod notify;
#[cfg(any(
    feature = "autostart",
    feature = "installer",
    feature = "notify",
    feature = "power",
    feature = "shell"
))]
mod platform;
#[cfg(feature = "power")]
pub mod power;
#[cfg(feature = "shell")]
pub mod shell;
#[cfg(any(feature = "crash", feature = "installer"))]
mod storage;
#[cfg(feature = "update")]
pub mod update;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OsPlugin {
    #[cfg(feature = "power")]
    power: bool,
    #[cfg(feature = "notify")]
    notify: bool,
    #[cfg(feature = "autostart")]
    autostart: bool,
    #[cfg(feature = "shell")]
    shell: bool,
    #[cfg(feature = "crash")]
    crash: bool,
    #[cfg(feature = "update")]
    update: bool,
    #[cfg(feature = "acl")]
    acl: bool,
    #[cfg(feature = "installer-jobs")]
    installer: bool,
}

impl OsPlugin {
    pub const fn all() -> Self {
        Self {
            #[cfg(feature = "power")]
            power: true,
            #[cfg(feature = "notify")]
            notify: true,
            #[cfg(feature = "autostart")]
            autostart: true,
            #[cfg(feature = "shell")]
            shell: true,
            #[cfg(feature = "crash")]
            crash: true,
            #[cfg(feature = "update")]
            update: true,
            #[cfg(feature = "acl")]
            acl: true,
            #[cfg(feature = "installer-jobs")]
            installer: true,
        }
    }

    #[cfg(feature = "power")]
    pub const fn with_power(mut self) -> Self {
        self.power = true;
        self
    }

    #[cfg(feature = "notify")]
    pub const fn with_notify(mut self) -> Self {
        self.notify = true;
        self
    }

    #[cfg(feature = "autostart")]
    pub const fn with_autostart(mut self) -> Self {
        self.autostart = true;
        self
    }

    #[cfg(feature = "shell")]
    pub const fn with_shell(mut self) -> Self {
        self.shell = true;
        self
    }

    #[cfg(feature = "crash")]
    pub const fn with_crash(mut self) -> Self {
        self.crash = true;
        self
    }

    #[cfg(feature = "update")]
    pub const fn with_update(mut self) -> Self {
        self.update = true;
        self
    }

    #[cfg(feature = "acl")]
    pub const fn with_acl(mut self) -> Self {
        self.acl = true;
        self
    }

    #[cfg(feature = "installer-jobs")]
    pub const fn with_installer(mut self) -> Self {
        self.installer = true;
        self
    }
}

impl Plugin for OsPlugin {
    fn build(&self, app: &mut App) {
        let _ = app;
        #[cfg(feature = "power")]
        if self.power {
            app.add_plugins(power::PowerPlugin);
        }
        #[cfg(feature = "notify")]
        if self.notify {
            app.add_plugins(notify::NotifyPlugin);
        }
        #[cfg(feature = "autostart")]
        if self.autostart {
            app.add_plugins(autostart::AutostartPlugin);
        }
        #[cfg(feature = "shell")]
        if self.shell {
            app.add_plugins(shell::ShellPlugin);
        }
        #[cfg(feature = "crash")]
        if self.crash {
            app.add_plugins(crash::CrashPlugin);
        }
        #[cfg(feature = "update")]
        if self.update {
            app.add_plugins(update::UpdatePlugin);
        }
        #[cfg(feature = "acl")]
        if self.acl {
            app.add_plugins(acl::AclPlugin);
        }
        #[cfg(feature = "installer-jobs")]
        if self.installer {
            app.add_plugins((
                ArtifactHttpPlugin,
                TemporaryIoPlugin,
                InstallIoPlugin,
                PackageActivationPlugin,
            ));
        }
    }
}
