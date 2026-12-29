use std::backtrace::Backtrace;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::panic::{self, PanicHookInfo};
use std::path::{Path, PathBuf};
use std::thread;

use tracing_appender::non_blocking::NonBlocking;
use tracing_appender::rolling::{Builder, Rotation};
use tracing_subscriber::EnvFilter;
use vmux_time::{CivilDateTime, Local, WallClock};

use crate::ServicePaths;
use crate::platform::NofollowNonblockApplied;

pub struct RollingLog {
    dir: PathBuf,
    prefix: String,
    max_files: usize,
}

impl RollingLog {
    pub const DEFAULT_MAX_FILES: usize = 7;

    pub fn new(dir: PathBuf, prefix: impl Into<String>) -> Self {
        Self {
            dir,
            prefix: prefix.into(),
            max_files: Self::DEFAULT_MAX_FILES,
        }
    }

    pub fn for_service(paths: &ServicePaths) -> Self {
        Self::new(ServicePaths::log_dir(), paths.log_prefix())
    }

    pub fn max_files(mut self, max_files: usize) -> Self {
        self.max_files = max_files;
        self
    }

    pub fn non_blocking_writer(&self) -> Option<NonBlocking> {
        fs::create_dir_all(&self.dir).ok()?;
        let appender = Builder::new()
            .rotation(Rotation::DAILY)
            .filename_prefix(&self.prefix)
            .filename_suffix("log")
            .max_log_files(self.max_files)
            .build(&self.dir)
            .ok()?;
        let (writer, guard) = tracing_appender::non_blocking(appender);
        Box::leak(Box::new(guard));
        Some(writer)
    }

    pub fn init_subscriber(&self, default_filter: &str, with_target: bool) {
        let filter =
            EnvFilter::try_from_env("VMUX_LOG").unwrap_or_else(|_| EnvFilter::new(default_filter));
        if let Some(writer) = self.non_blocking_writer() {
            let _ = tracing_subscriber::fmt()
                .with_env_filter(filter)
                .with_writer(writer)
                .with_ansi(false)
                .with_target(with_target)
                .try_init();
            return;
        }
        let (writer, guard) = tracing_appender::non_blocking(io::stderr());
        Box::leak(Box::new(guard));
        let _ = tracing_subscriber::fmt()
            .with_env_filter(filter)
            .with_writer(writer)
            .with_target(with_target)
            .try_init();
    }
}

struct CrashRecord(String);

impl From<&PanicHookInfo<'_>> for CrashRecord {
    fn from(info: &PanicHookInfo<'_>) -> Self {
        let message = info
            .payload()
            .downcast_ref::<&str>()
            .map(|text| (*text).to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "<non-string panic payload>".to_string());
        let location = info
            .location()
            .map(|location| {
                format!(
                    "{}:{}:{}",
                    location.file(),
                    location.line(),
                    location.column()
                )
            })
            .unwrap_or_else(|| "<unknown location>".to_string());
        let backtrace = Backtrace::force_capture().to_string();
        let ts = CivilDateTime::from(Local(WallClock)).to_string();
        let thread = thread::current().name().unwrap_or("<unnamed>").to_string();
        Self(PanicHook::format_crash_record(
            &ts, &thread, &location, &message, &backtrace,
        ))
    }
}

struct CrashRecordAppended(());

impl From<(&Path, &str)> for CrashRecordAppended {
    fn from((file_path, record): (&Path, &str)) -> Self {
        if let Some(dir) = file_path.parent() {
            let _ = fs::create_dir_all(dir);
        }
        let mut options = OpenOptions::new();
        options.create(true).append(true);
        let _ = NofollowNonblockApplied::from(&mut options);
        if let Ok(mut file) = options.open(file_path)
            && file.metadata().is_ok_and(|metadata| metadata.is_file())
        {
            let _ = file.write_all(record.as_bytes());
            let _ = file.flush();
        }
        Self(())
    }
}

pub struct PanicHook {
    resolve_path: Box<dyn Fn() -> Option<PathBuf> + Send + Sync>,
}

impl PanicHook {
    pub fn install<F>(log_path: F)
    where
        F: Fn() -> Option<PathBuf> + Send + Sync + 'static,
    {
        let hook = Self {
            resolve_path: Box::new(log_path),
        };
        let previous = panic::take_hook();
        panic::set_hook(Box::new(move |info| {
            let record = CrashRecord::from(info).0;
            if let Some(path) = (hook.resolve_path)() {
                let _ = CrashRecordAppended::from((path.as_path(), record.as_str()));
            }
            previous(info);
        }));
    }

    pub fn install_for_service() {
        Self::install(|| Some(ServicePaths::current().current_log()));
    }

    pub fn format_crash_record(
        ts: &str,
        thread: &str,
        location: &str,
        message: &str,
        backtrace: &str,
    ) -> String {
        format!("[{ts}] PANIC thread={thread} at {location}\n{message}\n{backtrace}\n")
    }
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use std::ffi::CString;
    #[cfg(unix)]
    use std::os::unix::fs::symlink;

    use super::*;
    use crate::Profile;

    #[test]
    fn named_profile_rolling_log_matches_current_log_filename() {
        let dir = tempfile::tempdir().unwrap();
        let paths = ServicePaths::for_profile(Profile::named("work"));
        let before = paths.current_log();
        let mut appender = Builder::new()
            .rotation(Rotation::DAILY)
            .filename_prefix(paths.log_prefix())
            .filename_suffix("log")
            .max_log_files(RollingLog::DEFAULT_MAX_FILES)
            .build(dir.path())
            .unwrap();
        writeln!(appender, "probe").unwrap();
        appender.flush().unwrap();
        let after = paths.current_log();

        let created: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(created.len(), 1);
        assert!(
            created[0] == before.file_name().unwrap() || created[0] == after.file_name().unwrap(),
            "created {:?}, expected {:?} or {:?}",
            created[0],
            before.file_name(),
            after.file_name()
        );
    }

    #[test]
    fn format_crash_record_contains_message_location_and_thread() {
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

    #[test]
    fn append_record_creates_parent_directories_and_writes_crash() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested").join("crash.log");
        let _ = CrashRecordAppended::from((path.as_path(), "first\n"));
        let _ = CrashRecordAppended::from((path.as_path(), "second\n"));
        assert_eq!(fs::read_to_string(&path).unwrap(), "first\nsecond\n");
    }

    #[test]
    fn non_blocking_writer_returns_none_when_dir_is_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let blocker = dir.path().join("blocker");
        fs::write(&blocker, b"not-a-dir").unwrap();
        let log = RollingLog::new(blocker, "vmux-test");
        assert!(log.non_blocking_writer().is_none());
    }

    #[cfg(unix)]
    #[test]
    fn append_record_refuses_symlink_and_fifo_without_blocking() {
        let dir = tempfile::tempdir().unwrap();
        let sentinel = dir.path().join("sentinel.log");
        fs::write(&sentinel, "original").unwrap();
        let link = dir.path().join("link.log");
        symlink(&sentinel, &link).unwrap();
        let _ = CrashRecordAppended::from((link.as_path(), "panic\n"));
        assert_eq!(fs::read_to_string(&sentinel).unwrap(), "original");

        let fifo = dir.path().join("pipe.log");
        let name = CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        let _ = CrashRecordAppended::from((fifo.as_path(), "panic\n"));
    }
}
