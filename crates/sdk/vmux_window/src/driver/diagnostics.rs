use std::sync::Once;

use bevy_app::App;
use bevy_log::BoxedFmtLayer;
use tracing_subscriber::Layer;
use vmux_profile::driver::logging::PanicHook as ProfilePanicHook;

pub struct PanicHook;

impl PanicHook {
    pub fn install() {
        static INSTALLED: Once = Once::new();
        INSTALLED.call_once(ProfilePanicHook::install_for_service);
    }
}

pub struct LogForward;

impl LogForward {
    pub fn stderr_layer(_app: &mut App) -> Option<BoxedFmtLayer> {
        let (writer, guard) = tracing_appender::non_blocking(std::io::stderr());
        Box::leak(Box::new(guard));
        Some(tracing_subscriber::fmt::layer().with_writer(writer).boxed())
    }
}
