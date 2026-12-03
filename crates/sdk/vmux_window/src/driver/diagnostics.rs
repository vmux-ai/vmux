use std::fs::OpenOptions;
use std::io::Write;
use std::panic::PanicHookInfo;
use std::path::Path;

use bevy_app::App;
use bevy_log::{BoxedFmtLayer, BoxedLayer};
use tracing_subscriber::Layer;
use vmux_profile::ServicePaths;

pub struct PanicHook;

impl PanicHook {
    pub fn install() {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let record = Self::crash_record_from(info);
            Self::write_crash(&record);
            previous(info);
        }));
    }

    fn crash_record_from(info: &PanicHookInfo<'_>) -> String {
        let message = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "<non-string panic payload>".to_string());
        let location = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_else(|| "<unknown location>".to_string());
        let backtrace = std::backtrace::Backtrace::force_capture().to_string();
        let ts = chrono::Local::now().to_rfc3339();
        let thread = std::thread::current()
            .name()
            .unwrap_or("<unnamed>")
            .to_string();
        Self::format_crash_record(&ts, &thread, &location, &message, &backtrace)
    }

    fn write_crash(record: &str) {
        Self::append_crash(
            &ServicePaths::log_dir(),
            &ServicePaths::current().current_log(),
            record,
        );
    }

    fn append_crash(dir: &Path, file_path: &Path, record: &str) {
        let _ = std::fs::create_dir_all(dir);
        if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(file_path) {
            let _ = file.write_all(record.as_bytes());
        }
    }

    fn format_crash_record(
        ts: &str,
        thread: &str,
        location: &str,
        message: &str,
        backtrace: &str,
    ) -> String {
        format!("[{ts}] PANIC thread={thread} at {location}\n{message}\n{backtrace}\n")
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
        let dir = ServicePaths::log_dir();
        std::fs::create_dir_all(&dir).ok()?;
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

#[cfg(test)]
mod tests {
    use super::PanicHook;

    #[test]
    fn format_crash_record_contains_message_and_location() {
        let out = PanicHook::format_crash_record(
            "2026-06-16T12:00:00Z",
            "main",
            "crates/vmux_desktop/src/main.rs:42:9",
            "boom",
            "<backtrace>",
        );
        assert!(out.contains("boom"), "got {out}");
        assert!(
            out.contains("crates/vmux_desktop/src/main.rs:42:9"),
            "got {out}"
        );
        assert!(out.contains("thread=main"), "got {out}");
        assert!(out.contains("PANIC"), "got {out}");
    }
}
