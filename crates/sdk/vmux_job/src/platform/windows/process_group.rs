use core::ffi::c_void;
use std::io;
use std::mem::size_of;
use std::os::windows::io::AsRawHandle;
use std::process::{Child, ExitStatus};
use std::ptr;
use std::thread;
use std::time::Duration;

use super::Deadline;
use crate::platform::win32_spec::{
    CTRL_BREAK_EVENT, JOB_OBJECT_EXTENDED_LIMIT_INFORMATION, JOB_TERMINATION_EXIT_CODE,
    JobObjectExtendedLimitInformation, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
    STILL_ACTIVE, Win32JobLimits,
};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateJobObjectW(lp_job_attributes: *const c_void, lp_name: *const u16) -> *mut c_void;

    fn SetInformationJobObject(
        h_job: *mut c_void,
        job_object_information_class: u32,
        lp_job_object_information: *const c_void,
        cb_job_object_information_length: u32,
    ) -> i32;

    fn AssignProcessToJobObject(h_job: *mut c_void, h_process: *mut c_void) -> i32;

    fn TerminateJobObject(h_job: *mut c_void, u_exit_code: u32) -> i32;

    fn CloseHandle(h_object: *mut c_void) -> i32;

    fn OpenProcess(
        dw_desired_access: u32,
        b_inherit_handle: i32,
        dw_process_id: u32,
    ) -> *mut c_void;

    fn TerminateProcess(h_process: *mut c_void, u_exit_code: u32) -> i32;

    fn GetExitCodeProcess(h_process: *mut c_void, lp_exit_code: *mut u32) -> i32;

    fn GenerateConsoleCtrlEvent(dw_ctrl_event: u32, dw_process_group_id: u32) -> i32;
}

pub(super) struct ObjectGuard {
    handle: *mut c_void,
}

unsafe impl Send for ObjectGuard {}

unsafe impl Sync for ObjectGuard {}

impl TryFrom<Win32JobLimits> for ObjectGuard {
    type Error = io::Error;

    fn try_from(limits: Win32JobLimits) -> Result<Self, Self::Error> {
        let handle = unsafe { CreateJobObjectW(ptr::null(), ptr::null()) };
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        let guard = Self { handle };
        let info = JobObjectExtendedLimitInformation::from(limits);
        let ok = unsafe {
            SetInformationJobObject(
                guard.handle,
                JOB_OBJECT_EXTENDED_LIMIT_INFORMATION,
                ptr::from_ref(&info).cast(),
                size_of::<JobObjectExtendedLimitInformation>() as u32,
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(guard)
    }
}

impl Drop for ObjectGuard {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            unsafe {
                let _ = TerminateJobObject(self.handle, JOB_TERMINATION_EXIT_CODE);
                let _ = CloseHandle(self.handle);
            }
            self.handle = ptr::null_mut();
        }
    }
}

struct ProcessHandleGuard(*mut c_void);

impl Drop for ProcessHandleGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = CloseHandle(self.0);
            }
            self.0 = ptr::null_mut();
        }
    }
}

pub(super) struct ChildHandle {
    pub(super) child: Option<Child>,
    pub(super) reaped: bool,
    pub(super) grace: Duration,
}

impl Drop for ChildHandle {
    fn drop(&mut self) {
        if !self.reaped
            && let Some(child) = self.child.as_mut()
        {
            let _ = child.kill();
            let _ = child.wait();
            self.reaped = true;
        }
    }
}

impl TryFrom<&mut ChildHandle> for ExitStatus {
    type Error = io::Error;

    fn try_from(handle: &mut ChildHandle) -> io::Result<Self> {
        let child = handle
            .child
            .as_mut()
            .ok_or_else(|| io::Error::other("owned child already taken"))?;
        let group = ProcessGroup::try_from(child.id()).ok();
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        if !handle.grace.is_zero() {
            if let Some(group) = &group
                && unsafe { GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, group.0) } == 0
            {
                let _ = <()>::try_from(group);
            }
            let deadline = Deadline::from(handle.grace.min(Duration::from_secs(3600)));
            while !bool::from(&deadline) {
                if let Some(status) = child.try_wait()? {
                    return Ok(status);
                }
                thread::sleep(Duration::from_millis(10));
            }
        }
        if let Some(group) = &group {
            let _ = <()>::try_from(group);
        }
        let _ = child.kill();
        child.wait()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProcessAlive(pub bool);

impl From<i32> for ProcessAlive {
    fn from(pid: i32) -> Self {
        if pid <= 0 {
            return Self(false);
        }
        let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid as u32) };
        if raw.is_null() {
            return Self(false);
        }
        let handle = ProcessHandleGuard(raw);
        let mut exit_code = 0u32;
        Self(unsafe {
            GetExitCodeProcess(handle.0, &mut exit_code) != 0 && exit_code == STILL_ACTIVE
        })
    }
}

pub struct ProcessGroup(u32);

impl TryFrom<u32> for ProcessGroup {
    type Error = io::Error;

    fn try_from(pid: u32) -> io::Result<Self> {
        if pid <= 1 {
            return Err(io::Error::other("invalid child PID"));
        }
        Ok(Self(pid))
    }
}

impl TryFrom<&ProcessGroup> for () {
    type Error = io::Error;

    fn try_from(group: &ProcessGroup) -> io::Result<Self> {
        let raw = unsafe { OpenProcess(PROCESS_TERMINATE, 0, group.0) };
        if raw.is_null() {
            return Ok(());
        }
        let handle = ProcessHandleGuard(raw);
        if unsafe { TerminateProcess(handle.0, JOB_TERMINATION_EXIT_CODE) } != 0 {
            return Ok(());
        }
        if !ProcessAlive::from(group.0 as i32).0 {
            return Ok(());
        }
        Err(io::Error::last_os_error())
    }
}

impl TryFrom<(&ObjectGuard, &Child)> for ProcessGroup {
    type Error = io::Error;

    fn try_from((job, child): (&ObjectGuard, &Child)) -> io::Result<Self> {
        if unsafe { AssignProcessToJobObject(job.handle, child.as_raw_handle().cast()) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(child.id()))
    }
}

impl TryFrom<(&ObjectGuard, u32)> for ProcessGroup {
    type Error = io::Error;

    fn try_from((job, exit_code): (&ObjectGuard, u32)) -> io::Result<Self> {
        if unsafe { TerminateJobObject(job.handle, exit_code) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(exit_code))
    }
}
