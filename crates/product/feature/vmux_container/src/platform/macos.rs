use std::fs::OpenOptions;
use std::os::unix::fs::OpenOptionsExt;

use bevy_app::App;

use super::ContainerPlatform;

pub(crate) struct Host;

impl ContainerPlatform for Host {
    fn supports_container_vm() -> bool {
        cfg!(target_arch = "aarch64")
    }

    fn apply_regular_log_open_flags(options: &mut OpenOptions) {
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }

    fn register_vm_ui(app: &mut App) {
        #[cfg(feature = "ui")]
        app.add_plugins(crate::ui::VmPage::plugin());
        #[cfg(not(feature = "ui"))]
        let _ = app;
    }

    fn register_explorer_ui(app: &mut App) {
        #[cfg(feature = "ui")]
        app.add_plugins((
            crate::ui::explorer::HttpPage::plugin(),
            crate::ui::explorer::SqlPage::plugin(),
        ));
        #[cfg(not(feature = "ui"))]
        let _ = app;
    }
}
