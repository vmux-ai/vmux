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

use crate::platform::NofollowNonblockApplied;
use crate::{CurrentServiceLog, ServiceLogPrefix, ServicePaths};

pub struct RollingLog {
    pub dir: PathBuf,
    pub prefix: String,
    pub max_files: usize,
}

impl RollingLog {
    pub const DEFAULT_MAX_FILES: usize = 7;
}

impl Default for RollingLog {
    fn default() -> Self {
        Self {
            dir: PathBuf::new(),
            prefix: String::new(),
            max_files: Self::DEFAULT_MAX_FILES,
        }
    }
}

impl From<&ServicePaths> for RollingLog {
    fn from(paths: &ServicePaths) -> Self {
        Self {
            dir: paths.log_dir.clone(),
            prefix: ServiceLogPrefix::from(paths).0,
            ..Self::default()
        }
    }
}

pub struct RollingLogWriter(pub Option<NonBlocking>);

impl From<&RollingLog> for RollingLogWriter {
    fn from(log: &RollingLog) -> Self {
        if fs::create_dir_all(&log.dir).is_err() {
            return Self(None);
        }
        let Ok(appender) = Builder::new()
            .rotation(Rotation::DAILY)
            .filename_prefix(&log.prefix)
            .filename_suffix("log")
            .max_log_files(log.max_files)
            .build(&log.dir)
        else {
            return Self(None);
        };
        let (writer, guard) = tracing_appender::non_blocking(appender);
        Box::leak(Box::new(guard));
        Self(Some(writer))
    }
}

pub struct SubscriberInstalled;

impl From<(&RollingLog, &str, bool)> for SubscriberInstalled {
    fn from((log, default_filter, with_target): (&RollingLog, &str, bool)) -> Self {
        let filter =
            EnvFilter::try_from_env("VMUX_LOG").unwrap_or_else(|_| EnvFilter::new(default_filter));
        if let Some(writer) = RollingLogWriter::from(log).0 {
            let _ = tracing_subscriber::fmt()
                .with_env_filter(filter)
                .with_writer(writer)
                .with_ansi(false)
                .with_target(with_target)
                .try_init();
            return Self;
        }
        let (writer, guard) = tracing_appender::non_blocking(io::stderr());
        Box::leak(Box::new(guard));
        let _ = tracing_subscriber::fmt()
            .with_env_filter(filter)
            .with_writer(writer)
            .with_target(with_target)
            .try_init();
        Self
    }
}

struct CrashRecord(String);

impl From<(&str, &str, &str, &str, &str)> for CrashRecord {
    fn from((ts, thread, location, message, backtrace): (&str, &str, &str, &str, &str)) -> Self {
        Self(format!(
            "[{ts}] PANIC thread={thread} at {location}\n{message}\n{backtrace}\n"
        ))
    }
}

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
        Self::from((
            ts.as_str(),
            thread.as_str(),
            location.as_str(),
            message.as_str(),
            backtrace.as_str(),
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

pub struct PanicLogResolver(pub Box<dyn Fn() -> Option<PathBuf> + Send + Sync>);

pub struct PanicHook;

impl From<PanicLogResolver> for PanicHook {
    fn from(resolver: PanicLogResolver) -> Self {
        let previous = panic::take_hook();
        panic::set_hook(Box::new(move |info| {
            let record = CrashRecord::from(info).0;
            if let Some(path) = (resolver.0)() {
                let _ = CrashRecordAppended::from((path.as_path(), record.as_str()));
            }
            previous(info);
        }));
        Self
    }
}

impl From<()> for PanicHook {
    fn from((): ()) -> Self {
        Self::from(PanicLogResolver(Box::new(|| {
            Some(PathBuf::from(CurrentServiceLog(&ServicePaths::from(()))))
        })))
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
        let paths = ServicePaths::from(Profile::from("work"));
        let before = PathBuf::from(CurrentServiceLog(&paths));
        let mut appender = Builder::new()
            .rotation(Rotation::DAILY)
            .filename_prefix(ServiceLogPrefix::from(&paths).0)
            .filename_suffix("log")
            .max_log_files(RollingLog::DEFAULT_MAX_FILES)
            .build(dir.path())
            .unwrap();
        writeln!(appender, "probe").unwrap();
        appender.flush().unwrap();
        let after = PathBuf::from(CurrentServiceLog(&paths));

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
        let out = CrashRecord::from((
            "2026-06-16T12:00:00Z",
            "main",
            "crates/vmux_desktop/src/main.rs:42:9",
            "boom",
            "<backtrace>",
        ))
        .0;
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
        let log = RollingLog {
            dir: blocker,
            prefix: "vmux-test".to_string(),
            ..RollingLog::default()
        };
        assert!(RollingLogWriter::from(&log).0.is_none());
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
