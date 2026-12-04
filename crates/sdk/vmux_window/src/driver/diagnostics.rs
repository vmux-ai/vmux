use bevy_app::App;
use bevy_log::{BoxedFmtLayer, BoxedLayer};
use tracing_subscriber::Layer;
use vmux_profile::ServicePaths;
use vmux_profile::logging::{PanicHook as ProfilePanicHook, RollingLog};

pub struct PanicHook;

impl PanicHook {
    pub fn install() {
        ProfilePanicHook::install_for_service();
    }
}

pub struct LogForward;

impl LogForward {
    pub fn stderr_layer(_app: &mut App) -> Option<BoxedFmtLayer> {
        let (writer, guard) = tracing_appender::non_blocking(std::io::stderr());
        Box::leak(Box::new(guard));
        Some(tracing_subscriber::fmt::layer().with_writer(writer).boxed())
    }

    pub fn file_layer(_app: &mut App) -> Option<BoxedLayer> {
        let writer = RollingLog::for_service(&ServicePaths::current()).non_blocking_writer()?;
        Some(
            tracing_subscriber::fmt::layer()
                .with_writer(writer)
                .with_ansi(false)
                .boxed(),
        )
    }
}
