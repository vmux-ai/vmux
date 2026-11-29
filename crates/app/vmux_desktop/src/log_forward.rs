use bevy::app::App;
use bevy::log::{BoxedFmtLayer, BoxedLayer};
use tracing_subscriber::Layer;
use vmux_profile::ServicePaths;

pub(crate) struct LogForward;

impl LogForward {
    pub(crate) fn stderr_layer(_app: &mut App) -> Option<BoxedFmtLayer> {
        let (writer, guard) = tracing_appender::non_blocking(std::io::stderr());
        Box::leak(Box::new(guard));
        Some(tracing_subscriber::fmt::layer().with_writer(writer).boxed())
    }

    pub(crate) fn file_layer(_app: &mut App) -> Option<BoxedLayer> {
        let dir = ServicePaths::log_dir();
        crate::driver::fs::DesktopFsIo::create_dir_all(&dir).ok()?;
        let appender = tracing_appender::rolling::Builder::new()
            .rotation(tracing_appender::rolling::Rotation::DAILY)
            .filename_prefix(format!("vmux-{}", ServicePaths::build_profile()))
            .filename_suffix("log")
            .max_log_files(7)
            .build(&dir)
            .ok()?;
        let (writer, guard) = tracing_appender::non_blocking(appender);
        Box::leak(Box::new(guard));
        Some(
            tracing_subscriber::fmt::layer()
                .with_writer(writer)
                .with_ansi(false)
                .boxed(),
        )
    }
}
