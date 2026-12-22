use core::ffi::c_void;
use std::mem;

use super::proc_codec::{FileTimeTicks, ProcessEntryRecord, ProcessTimesRecord, WinProcessMetrics};

const TH32CS_SNAPPROCESS: u32 = 0x0000_0002;
const PROCESS_QUERY_INFORMATION: u32 = 0x0400;
const PROCESS_VM_READ: u32 = 0x0010;
const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
const INVALID_HANDLE_VALUE: isize = -1;
const MAX_PATH: usize = 260;

#[repr(C)]
struct ProcessEntry32W {
    dw_size: u32,
    cnt_usage: u32,
    th32_process_id: u32,
    th32_default_heap_id: usize,
    th32_module_id: u32,
    cnt_threads: u32,
    th32_parent_process_id: u32,
    pc_pri_class_base: i32,
    dw_flags: u32,
    sz_exe_file: [u16; MAX_PATH],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct FileTime {
    dw_low_date_time: u32,
    dw_high_date_time: u32,
}

#[repr(C)]
#[derive(Default)]
struct ProcessMemoryCounters {
    cb: u32,
    page_fault_count: u32,
    peak_working_set_size: usize,
    working_set_size: usize,
    quota_peak_paged_pool_usage: usize,
    quota_paged_pool_usage: usize,
    quota_peak_non_paged_pool_usage: usize,
    quota_non_paged_pool_usage: usize,
    pagefile_usage: usize,
    peak_pagefile_usage: usize,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateToolhelp32Snapshot(dw_flags: u32, th32_process_id: u32) -> *mut c_void;

    fn Process32FirstW(h_snapshot: *mut c_void, lppe: *mut ProcessEntry32W) -> i32;

    fn Process32NextW(h_snapshot: *mut c_void, lppe: *mut ProcessEntry32W) -> i32;

    fn OpenProcess(
        dw_desired_access: u32,
        b_inherit_handle: i32,
        dw_process_id: u32,
    ) -> *mut c_void;

    fn QueryFullProcessImageNameW(
        h_process: *mut c_void,
        dw_flags: u32,
        lp_exe_name: *mut u16,
        lpdw_size: *mut u32,
    ) -> i32;

    fn GetProcessTimes(
        h_process: *mut c_void,
        lp_creation_time: *mut FileTime,
        lp_exit_time: *mut FileTime,
        lp_kernel_time: *mut FileTime,
        lp_user_time: *mut FileTime,
    ) -> i32;

    fn K32GetProcessMemoryInfo(
        h_process: *mut c_void,
        ppsmem_counters: *mut ProcessMemoryCounters,
        cb: u32,
    ) -> i32;

    fn CloseHandle(h_object: *mut c_void) -> i32;
}

struct HandleGuard(*mut c_void);

impl Drop for HandleGuard {
    fn drop(&mut self) {
        if !self.0.is_null() && (self.0 as isize) != INVALID_HANDLE_VALUE {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

pub(super) struct Win32ProcessSnapshot {
    entries: Vec<ProcessEntryRecord>,
}

impl Win32ProcessSnapshot {
    pub(super) fn capture() -> Self {
        let raw = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if raw.is_null() || (raw as isize) == INVALID_HANDLE_VALUE {
            return Self {
                entries: Vec::new(),
            };
        }
        let guard = HandleGuard(raw);
        let mut entry = unsafe { mem::zeroed::<ProcessEntry32W>() };
        entry.dw_size = mem::size_of::<ProcessEntry32W>() as u32;
        let mut entries = Vec::new();
        if unsafe { Process32FirstW(guard.0, &mut entry) } == 0 {
            return Self { entries };
        }
        loop {
            entries.push(ProcessEntryRecord::from_wide_exe(
                entry.th32_process_id,
                entry.th32_parent_process_id,
                &entry.sz_exe_file,
            ));
            if unsafe { Process32NextW(guard.0, &mut entry) } == 0 {
                break;
            }
        }
        Self { entries }
    }

    pub(super) fn entries(&self) -> &[ProcessEntryRecord] {
        &self.entries
    }
}

pub(super) struct Win32ProcessQuery(pub(super) u32);

impl Win32ProcessQuery {
    pub(super) fn read_executable(&self) -> String {
        let Some(guard) = self.open_limited() else {
            return String::new();
        };
        let mut buffer = vec![0u16; 1024];
        let mut len = buffer.len() as u32;
        let ok = unsafe { QueryFullProcessImageNameW(guard.0, 0, buffer.as_mut_ptr(), &mut len) };
        if ok == 0 || len == 0 {
            return String::new();
        }
        let used = (len as usize).min(buffer.len());
        String::from_utf16_lossy(&buffer[..used])
    }

    pub(super) fn read_metrics(&self) -> Option<WinProcessMetrics> {
        let guard = self.open_query_memory().or_else(|| self.open_limited())?;
        let (mut creation, mut exit, mut kernel, mut user) = (
            FileTime::default(),
            FileTime::default(),
            FileTime::default(),
            FileTime::default(),
        );
        if unsafe { GetProcessTimes(guard.0, &mut creation, &mut exit, &mut kernel, &mut user) }
            == 0
        {
            return None;
        }
        let mut counters = ProcessMemoryCounters {
            cb: mem::size_of::<ProcessMemoryCounters>() as u32,
            ..Default::default()
        };
        let mem_ok = unsafe {
            K32GetProcessMemoryInfo(
                guard.0,
                &mut counters,
                mem::size_of::<ProcessMemoryCounters>() as u32,
            )
        };
        let working_set_bytes = if mem_ok != 0 {
            counters.working_set_size as u64
        } else {
            0
        };
        Some(WinProcessMetrics {
            times: ProcessTimesRecord {
                creation: FileTimeTicks::from_parts(
                    creation.dw_low_date_time,
                    creation.dw_high_date_time,
                ),
                kernel: FileTimeTicks::from_parts(
                    kernel.dw_low_date_time,
                    kernel.dw_high_date_time,
                ),
                user: FileTimeTicks::from_parts(user.dw_low_date_time, user.dw_high_date_time),
            },
            working_set_bytes,
        })
    }

    fn open_query_memory(&self) -> Option<HandleGuard> {
        let raw = unsafe { OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, 0, self.0) };
        (!raw.is_null()).then_some(HandleGuard(raw))
    }

    fn open_limited(&self) -> Option<HandleGuard> {
        let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, self.0) };
        (!raw.is_null()).then_some(HandleGuard(raw))
    }
}
