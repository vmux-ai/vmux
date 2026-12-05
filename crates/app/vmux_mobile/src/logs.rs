use vmux_profile::RemoteAppPaths;
use vmux_profile::driver::logging::{PanicHook, RollingLog};

pub struct Logs;

impl Logs {
    pub fn start() {
        let Some(paths) = RemoteAppPaths::current() else {
            return;
        };
        RollingLog::new(paths.log_dir(), "vmux-mobile").init_subscriber("info", true);
        PanicHook::install(|| RemoteAppPaths::current().map(|paths| paths.panic_log()));
    }
}
