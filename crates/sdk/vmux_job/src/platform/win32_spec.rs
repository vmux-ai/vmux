pub(crate) const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION: u32 = 9;
pub(crate) const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x0000_2000;
pub(crate) const CREATE_NO_WINDOW: u32 = 0x0800_0000;
pub(crate) const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
pub(crate) const ISOLATED_CREATION_FLAGS: u32 = CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP;
pub(crate) const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
pub(crate) const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;
pub(crate) const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x0000_0010;
#[cfg(target_os = "windows")]
pub(crate) const PROCESS_TERMINATE: u32 = 0x0001;
#[cfg(target_os = "windows")]
pub(crate) const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
#[cfg(target_os = "windows")]
pub(crate) const STILL_ACTIVE: u32 = 259;
#[cfg(target_os = "windows")]
pub(crate) const CTRL_BREAK_EVENT: u32 = 1;
#[cfg(target_os = "windows")]
pub(crate) const JOB_TERMINATION_EXIT_CODE: u32 = 1;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct JobObjectBasicLimitInformation {
    pub(crate) _per_process_user_time_limit: i64,
    pub(crate) _per_job_user_time_limit: i64,
    pub(crate) limit_flags: u32,
    pub(crate) _minimum_working_set_size: usize,
    pub(crate) _maximum_working_set_size: usize,
    pub(crate) _active_process_limit: u32,
    pub(crate) _affinity: usize,
    pub(crate) _priority_class: u32,
    pub(crate) _scheduling_class: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct IoCounters {
    pub(crate) _read_operation_count: u64,
    pub(crate) _write_operation_count: u64,
    pub(crate) _other_operation_count: u64,
    pub(crate) _read_transfer_count: u64,
    pub(crate) _write_transfer_count: u64,
    pub(crate) _other_transfer_count: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct JobObjectExtendedLimitInformation {
    pub(crate) basic_limit_information: JobObjectBasicLimitInformation,
    pub(crate) _io_info: IoCounters,
    pub(crate) _process_memory_limit: usize,
    pub(crate) _job_memory_limit: usize,
    pub(crate) _peak_process_memory_used: usize,
    pub(crate) _peak_job_memory_used: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Win32JobLimits {
    pub(crate) kill_on_job_close: bool,
}

impl Default for Win32JobLimits {
    fn default() -> Self {
        Self {
            kill_on_job_close: true,
        }
    }
}

impl From<Win32JobLimits> for JobObjectExtendedLimitInformation {
    fn from(limits: Win32JobLimits) -> Self {
        let mut info = Self::default();
        if limits.kill_on_job_close {
            info.basic_limit_information.limit_flags |= JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        }
        info
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Win32CommandFlags {
    pub(crate) no_window: bool,
    pub(crate) new_process_group: bool,
}

impl Default for Win32CommandFlags {
    fn default() -> Self {
        Self {
            no_window: true,
            new_process_group: true,
        }
    }
}

impl From<Win32CommandFlags> for u32 {
    fn from(flags: Win32CommandFlags) -> Self {
        let mut raw = 0u32;
        if flags.no_window {
            raw |= CREATE_NO_WINDOW;
        }
        if flags.new_process_group {
            raw |= CREATE_NEW_PROCESS_GROUP;
        }
        raw
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Win32BoundedReadSpec {
    pub(crate) max_bytes: usize,
    pub(crate) reject_reparse_points: bool,
}

impl From<usize> for Win32BoundedReadSpec {
    fn from(max_bytes: usize) -> Self {
        Self {
            max_bytes,
            reject_reparse_points: true,
        }
    }
}

impl From<Win32BoundedReadSpec> for u32 {
    fn from(spec: Win32BoundedReadSpec) -> Self {
        if spec.reject_reparse_points {
            FILE_FLAG_OPEN_REPARSE_POINT
        } else {
            0
        }
    }
}

impl TryFrom<(Win32BoundedReadSpec, u32)> for Win32BoundedReadSpec {
    type Error = ();

    fn try_from((spec, attributes): (Win32BoundedReadSpec, u32)) -> Result<Self, Self::Error> {
        if attributes & FILE_ATTRIBUTE_DIRECTORY != 0 {
            return Err(());
        }
        if spec.reject_reparse_points && (attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0) {
            return Err(());
        }
        Ok(spec)
    }
}

impl TryFrom<(Win32BoundedReadSpec, u64)> for Win32BoundedReadSpec {
    type Error = ();

    fn try_from((spec, size): (Win32BoundedReadSpec, u64)) -> Result<Self, Self::Error> {
        if size <= spec.max_bytes as u64 {
            Ok(spec)
        } else {
            Err(())
        }
    }
}

#[cfg(test)]
mod tests {
    use std::mem::size_of;
    use std::time::Duration;

    use super::*;
    use crate::handle::BoundedProcessOptions;

    #[test]
    fn job_object_limit_flags_and_ffi_layout_match_win32_abi() {
        assert_eq!(JOB_OBJECT_EXTENDED_LIMIT_INFORMATION, 9);
        assert_eq!(JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, 0x2000);
        assert_eq!(size_of::<IoCounters>(), 48);
        #[cfg(target_pointer_width = "64")]
        {
            assert_eq!(size_of::<JobObjectBasicLimitInformation>(), 64);
            assert_eq!(size_of::<JobObjectExtendedLimitInformation>(), 144);
        }
        #[cfg(target_pointer_width = "32")]
        {
            assert_eq!(size_of::<JobObjectBasicLimitInformation>(), 48);
            assert_eq!(size_of::<JobObjectExtendedLimitInformation>(), 112);
        }

        let kill_on_close = JobObjectExtendedLimitInformation::from(Win32JobLimits::default());
        assert_eq!(
            kill_on_close.basic_limit_information.limit_flags,
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
        );
        assert_eq!(kill_on_close._job_memory_limit, 0);

        let unlimited = JobObjectExtendedLimitInformation::from(Win32JobLimits {
            kill_on_job_close: false,
        });
        assert_eq!(unlimited.basic_limit_information.limit_flags, 0);
    }

    #[test]
    fn command_flags_combine_no_window_and_new_process_group() {
        assert_eq!(ISOLATED_CREATION_FLAGS, 0x0800_0200);
        assert_eq!(u32::from(Win32CommandFlags::default()), 0x0800_0200);
        assert_eq!(
            u32::from(Win32CommandFlags {
                no_window: true,
                new_process_group: false,
            }),
            CREATE_NO_WINDOW
        );
        assert_eq!(
            u32::from(Win32CommandFlags {
                no_window: false,
                new_process_group: true,
            }),
            CREATE_NEW_PROCESS_GROUP
        );
        assert_eq!(
            u32::from(Win32CommandFlags {
                no_window: false,
                new_process_group: false,
            }),
            0
        );
    }

    #[test]
    fn bounded_read_spec_rejects_reparse_points_directories_and_oversized_files() {
        let spec = Win32BoundedReadSpec::from(4096);
        assert_eq!(u32::from(spec), FILE_FLAG_OPEN_REPARSE_POINT);
        assert_eq!(FILE_FLAG_OPEN_REPARSE_POINT, 0x0020_0000);
        assert!(Win32BoundedReadSpec::try_from((spec, 0x0000_0080u32)).is_ok());
        assert!(Win32BoundedReadSpec::try_from((spec, FILE_ATTRIBUTE_REPARSE_POINT)).is_err());
        assert!(Win32BoundedReadSpec::try_from((spec, FILE_ATTRIBUTE_DIRECTORY)).is_err());
        assert!(
            Win32BoundedReadSpec::try_from((
                spec,
                FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DIRECTORY,
            ))
            .is_err()
        );
        assert!(Win32BoundedReadSpec::try_from((spec, 4096u64)).is_ok());
        assert!(Win32BoundedReadSpec::try_from((spec, 4097u64)).is_err());

        let relaxed = Win32BoundedReadSpec {
            max_bytes: 64,
            reject_reparse_points: false,
        };
        assert_eq!(u32::from(relaxed), 0);
        assert!(Win32BoundedReadSpec::try_from((relaxed, FILE_ATTRIBUTE_REPARSE_POINT)).is_ok());
        assert!(Win32BoundedReadSpec::try_from((relaxed, FILE_ATTRIBUTE_DIRECTORY)).is_err());
    }

    #[test]
    fn bounded_process_options_preserve_timeouts_limits_and_group_flags() {
        let options = BoundedProcessOptions {
            combined_limit: true,
            grace: Duration::from_millis(75),
            drain_timeout: Duration::from_millis(300),
            capture_stderr: false,
            kill_group_on_exit: false,
            stdin: Some(b"payload".to_vec()),
            ..BoundedProcessOptions::from((Duration::from_secs(12), 65_536))
        };
        assert_eq!(options.timeout, Duration::from_secs(12));
        assert_eq!(options.max_output_bytes, 65_536);
        assert!(options.combined_limit);
        assert_eq!(options.grace, Duration::from_millis(75));
        assert_eq!(options.drain_timeout, Duration::from_millis(300));
        assert!(!options.capture_stderr);
        assert!(!options.kill_group_on_exit);
        assert_eq!(options.stdin.as_deref(), Some(b"payload".as_slice()));
    }
}
